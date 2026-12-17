pub mod manage_view;
mod model;
mod queue;
mod rules;
mod storage;
pub mod view;
pub(crate) mod web;
mod write;

pub use model::{
    CustomLineup, Lineup, LineupManagementData, LineupPreview, LineupReference, StagedLineup,
    SystemLineup, SystemLineupKey, WatchNow,
};
pub use rules::{LineupError, LineupErrorField, LineupRejection, LineupRejectionCode};
pub use write::{
    LineupChanges, SaveCustomLineup, create_custom_lineup, delete_lineup, reorder_lineups,
    save_custom_lineup, set_lineup_watchlists, update_lineup,
};

use crate::features::watchlists::{
    CooldownCutoff, WatchlistRank, WatchlistSummary, Watchlists, all_summaries_in, compare_recency,
    hydrate, ranks_in, summaries_by_ids,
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

/// What Watch Now renders: the enabled lineup `selected_key` names on stage
/// while it has eligible watchlists, otherwise the only visible lineup on
/// stage or a picker over every visible lineup.
pub async fn read_watch_now(
    lists: &Watchlists,
    selected_key: Option<&str>,
) -> Result<WatchNow, DbErr> {
    storage::ensure_system_lineups_seeded(&lists.0).await?;
    let transaction = lists.0.begin().await?;
    let cutoff = CooldownCutoff::read(&transaction).await?;
    let enabled = storage::configured_lineups(&transaction)
        .await?
        .into_iter()
        .filter(|entry| entry.identity().enabled)
        .collect::<Vec<_>>();
    let selected = selected_key.and_then(|key| {
        enabled
            .iter()
            .find(|entry| view::watch_now_key(entry.reference()) == key.trim())
    });
    let staged = match selected {
        Some(selected) => stage(&transaction, &cutoff, &enabled, selected).await?,
        None => None,
    };
    let watch_now = match staged {
        Some(staged) => WatchNow::Stage(staged),
        None => picker(&transaction, &cutoff, enabled).await?,
    };
    transaction.commit().await?;
    Ok(watch_now)
}

/// `selected` on stage, or `None` while it has no eligible watchlist.
async fn stage<C: ConnectionTrait>(
    database: &C,
    cutoff: &CooldownCutoff,
    enabled: &[storage::StoredLineup],
    selected: &storage::StoredLineup,
) -> Result<Option<StagedLineup>, DbErr> {
    let admission = std::iter::once(selected).collect();
    let mut ids =
        queue::first_eligible(database, cutoff, &admission, view::UPCOMING_LIMIT + 1).await?;
    if ids.is_empty() {
        return Ok(None);
    }
    let has_more = ids.len() > view::UPCOMING_LIMIT;
    ids.truncate(view::UPCOMING_LIMIT);
    let others = enabled
        .iter()
        .filter(|entry| entry.identity().id != selected.identity().id)
        .collect();
    let other_lineups_visible = queue::any_eligible(database, cutoff, &others).await?;
    Ok(Some(StagedLineup {
        identity: selected.identity().clone(),
        reference: selected.reference(),
        next_up: summaries_by_ids(database, &ids).await?,
        has_more,
        other_lineups_visible,
    }))
}

/// The only visible lineup on stage, or a picker over every visible lineup.
async fn picker<C: ConnectionTrait>(
    database: &C,
    cutoff: &CooldownCutoff,
    enabled: Vec<storage::StoredLineup>,
) -> Result<WatchNow, DbErr> {
    let mut queues = queue::rotation_queues(database, cutoff, view::UPCOMING_LIMIT).await?;
    let mut visible = enabled
        .into_iter()
        .filter_map(|entry| {
            let queue = queues.remove(&entry.identity().id)?;
            Some((entry, queue))
        })
        .collect::<Vec<_>>();
    if let [(entry, queue)] = visible.as_slice() {
        return Ok(WatchNow::Stage(StagedLineup {
            identity: entry.identity().clone(),
            reference: entry.reference(),
            next_up: summaries_by_ids(database, &queue.watchlist_ids).await?,
            has_more: queue.eligible_count > view::UPCOMING_LIMIT,
            other_lineups_visible: false,
        }));
    }
    for (_, queue) in &mut visible {
        queue.watchlist_ids.truncate(view::FEATURED_LIMIT);
    }
    let mut shown = visible
        .iter()
        .flat_map(|(_, queue)| &queue.watchlist_ids)
        .copied()
        .collect::<Vec<_>>();
    shown.sort_unstable();
    shown.dedup();
    let summaries = summaries_by_ids(database, &shown).await?;
    let summaries_by_id = by_id(&summaries);
    Ok(WatchNow::Picker(
        visible
            .into_iter()
            .map(|(entry, queue)| {
                let reference = entry.reference();
                let (storage::StoredLineup::System { identity, .. }
                | storage::StoredLineup::Custom { identity }) = entry;
                LineupPreview {
                    identity,
                    reference,
                    eligible_count: queue.eligible_count,
                    next_up: pick(&queue.watchlist_ids, &summaries_by_id),
                }
            })
            .collect(),
    ))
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
}

fn pick(ids: &[i64], summaries: &HashMap<i64, &WatchlistSummary>) -> Vec<WatchlistSummary> {
    ids.iter()
        .filter_map(|id| summaries.get(id).map(|summary| (*summary).clone()))
        .collect()
}
