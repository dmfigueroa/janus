pub mod manage_view;
mod model;
mod rules;
mod storage;
pub mod view;
pub(crate) mod web;
mod write;

pub use model::{
    CustomLineup, Lineup, LineupManagementData, LineupPreview, LineupReference, SystemLineup,
    SystemLineupKey,
};
pub use rules::{LineupError, LineupErrorField, LineupRejection, LineupRejectionCode};
pub use write::{
    LineupChanges, SaveCustomLineup, create_custom_lineup, delete_lineup, reorder_lineups,
    save_custom_lineup, set_lineup_watchlists, update_lineup,
};

use crate::features::watchlists::{
    CooldownCutoff, WatchlistRank, WatchlistSummary, Watchlists, all_summaries_in, compare_recency,
    hydrate, ranks_in,
};
use sea_orm::{ConnectionTrait, DbErr, TransactionTrait};
use std::collections::{HashMap, HashSet};

pub async fn read_lineup_management(lists: &Watchlists) -> Result<LineupManagementData, DbErr> {
    storage::ensure_system_lineups_seeded(&lists.0).await?;
    let transaction = lists.0.begin().await?;
    let mut summaries = all_summaries_in(&transaction).await?;
    let cutoff = CooldownCutoff::read(&transaction).await?;
    let configured = storage::configured_lineups(&transaction).await?;
    let memberships = storage::memberships(&transaction).await?;
    transaction.commit().await?;
    summaries.sort_by(compare_recency);
    let ranks = summaries
        .iter()
        .map(WatchlistRank::from)
        .collect::<Vec<_>>();
    let summaries_by_id = by_id(&summaries);
    let lineups = configured
        .into_iter()
        .map(|entry| {
            rank_lineup(entry, &ranks, &memberships, &cutoff).into_lineup(&summaries_by_id)
        })
        .collect();
    Ok(LineupManagementData {
        lineups,
        watchlists: summaries,
    })
}

pub async fn read_lineups(lists: &Watchlists) -> Result<Vec<Lineup>, DbErr> {
    Ok(read_lineup_management(lists).await?.lineups)
}

/// Every lineup with summaries for only the eligible watchlists Watch Now can show.
pub async fn read_watch_now_lineups(lists: &Watchlists) -> Result<Vec<LineupPreview>, DbErr> {
    storage::ensure_system_lineups_seeded(&lists.0).await?;
    let transaction = lists.0.begin().await?;
    let ranks = rotation_ranks(&transaction).await?;
    let cutoff = CooldownCutoff::read(&transaction).await?;
    let configured = storage::configured_lineups(&transaction).await?;
    let memberships = storage::memberships(&transaction).await?;
    let ranked = configured
        .into_iter()
        .map(|entry| rank_lineup(entry, &ranks, &memberships, &cutoff))
        .collect::<Vec<_>>();
    let shown = ranked
        .iter()
        .flat_map(|lineup| lineup.eligible.iter().take(view::UPCOMING_LIMIT))
        .copied()
        .collect();
    let summaries = hydrate_ranked(&transaction, &ranks, &shown).await?;
    transaction.commit().await?;
    let summaries_by_id = by_id(&summaries);
    Ok(ranked
        .into_iter()
        .map(|lineup| lineup.into_preview(&summaries_by_id))
        .collect())
}

pub async fn read_lineup(
    lists: &Watchlists,
    reference: LineupReference,
) -> Result<Option<Lineup>, DbErr> {
    if matches!(reference, LineupReference::Custom(id) if id <= 0) {
        return Ok(None);
    }
    storage::ensure_system_lineups_seeded(&lists.0).await?;
    let transaction = lists.0.begin().await?;
    let configured = storage::configured_lineups(&transaction).await?;
    let Some(entry) = configured
        .into_iter()
        .find(|entry| entry.reference() == reference)
    else {
        transaction.commit().await?;
        return Ok(None);
    };
    let ranks = rotation_ranks(&transaction).await?;
    let cutoff = CooldownCutoff::read(&transaction).await?;
    let memberships = match entry {
        storage::StoredLineup::System { .. } => HashMap::new(),
        storage::StoredLineup::Custom { .. } => storage::memberships(&transaction).await?,
    };
    let ranked = rank_lineup(entry, &ranks, &memberships, &cutoff);
    let shown = ranked
        .configured
        .iter()
        .chain(&ranked.eligible)
        .copied()
        .collect();
    let summaries = hydrate_ranked(&transaction, &ranks, &shown).await?;
    transaction.commit().await?;
    Ok(Some(ranked.into_lineup(&by_id(&summaries))))
}

async fn rotation_ranks<C: ConnectionTrait>(database: &C) -> Result<Vec<WatchlistRank>, DbErr> {
    let mut ranks = ranks_in(database).await?;
    ranks.sort_by(|left, right| left.watchlist.compare_recency(&right.watchlist));
    Ok(ranks)
}

async fn hydrate_ranked<C: ConnectionTrait>(
    database: &C,
    ranks: &[WatchlistRank],
    shown: &HashSet<i64>,
) -> Result<Vec<WatchlistSummary>, DbErr> {
    let headers = ranks
        .iter()
        .filter(|rank| shown.contains(&rank.watchlist.id))
        .map(|rank| rank.watchlist.clone())
        .collect::<Vec<_>>();
    let ids = headers.iter().map(|header| header.id).collect::<Vec<_>>();
    hydrate(database, headers, &ids).await
}

fn by_id(summaries: &[WatchlistSummary]) -> HashMap<i64, &WatchlistSummary> {
    summaries
        .iter()
        .map(|summary| (summary.watchlist.id, summary))
        .collect()
}

/// Watchlist identifiers a lineup holds, in rotation order.
struct RankedLineup {
    entry: storage::StoredLineup,
    configured: Vec<i64>,
    eligible: Vec<i64>,
}

fn rank_lineup(
    entry: storage::StoredLineup,
    ranks: &[WatchlistRank],
    memberships: &HashMap<i64, HashSet<i64>>,
    cutoff: &CooldownCutoff,
) -> RankedLineup {
    let rotating = ranks.iter().filter(|rank| {
        rank.next_media_type.is_some()
            && !rank.watchlist.is_paused()
            && !rank.watchlist.is_cooling_down(cutoff)
    });
    let (configured, eligible) = match &entry {
        storage::StoredLineup::System { system_key, .. } => {
            let eligible = rotating
                .filter(|rank| {
                    rank.next_media_type.is_some_and(|media_type| {
                        SystemLineupKey::for_media_type(media_type) == *system_key
                    })
                })
                .map(|rank| rank.watchlist.id)
                .collect();
            (Vec::new(), eligible)
        }
        storage::StoredLineup::Custom { identity } => {
            let members = memberships.get(&identity.id);
            let is_member = |rank: &&WatchlistRank| {
                members.is_some_and(|members| members.contains(&rank.watchlist.id))
            };
            let configured = ranks
                .iter()
                .filter(is_member)
                .map(|rank| rank.watchlist.id)
                .collect();
            let eligible = rotating
                .filter(is_member)
                .map(|rank| rank.watchlist.id)
                .collect();
            (configured, eligible)
        }
    };
    RankedLineup {
        entry,
        configured,
        eligible,
    }
}

impl RankedLineup {
    fn into_lineup(self, summaries: &HashMap<i64, &WatchlistSummary>) -> Lineup {
        let eligible_watchlists = pick(&self.eligible, summaries);
        match self.entry {
            storage::StoredLineup::System {
                identity,
                system_key,
            } => Lineup::System(SystemLineup {
                identity,
                system_key,
                eligible_watchlists,
            }),
            storage::StoredLineup::Custom { identity } => Lineup::Custom(CustomLineup {
                identity,
                configured_watchlists: pick(&self.configured, summaries),
                eligible_watchlists,
            }),
        }
    }

    fn into_preview(self, summaries: &HashMap<i64, &WatchlistSummary>) -> LineupPreview {
        let reference = self.entry.reference();
        let shown = self.eligible.len().min(view::UPCOMING_LIMIT);
        let next_up = pick(&self.eligible[..shown], summaries);
        let (storage::StoredLineup::System { identity, .. }
        | storage::StoredLineup::Custom { identity }) = self.entry;
        LineupPreview {
            identity,
            reference,
            eligible_count: self.eligible.len(),
            next_up,
        }
    }
}

fn pick(ids: &[i64], summaries: &HashMap<i64, &WatchlistSummary>) -> Vec<WatchlistSummary> {
    ids.iter()
        .filter_map(|id| summaries.get(id).map(|summary| (*summary).clone()))
        .collect()
}
