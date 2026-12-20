pub mod manage_view;
mod model;
mod rules;
mod storage;
pub mod view;
pub(crate) mod web;
mod write;

pub use model::{
    CustomLineup, Lineup, LineupManagementData, LineupOverview, LineupPreview, LineupReference,
    StagedLineup, SystemLineup, SystemLineupKey, WatchNow,
};
pub use rules::{LineupError, LineupErrorField, LineupRejection, LineupRejectionCode};
pub use write::{
    LineupChanges, SaveCustomLineup, create_custom_lineup, delete_lineup, reorder_lineups,
    save_custom_lineup, set_lineup_watchlists, update_lineup,
};

use crate::database::entities::lineups;
use crate::features::watchlists::{
    CooldownCutoff, WatchlistRank, WatchlistRecord, Watchlists, all_summaries_in, compare_recency,
    hydrate,
};
use model::RankedLineup;
use sea_orm::{DbErr, TransactionTrait};
use std::collections::{HashMap, HashSet};

pub async fn read_lineup_management(lists: &Watchlists) -> Result<LineupManagementData, DbErr> {
    let (transaction, configured) = storage::begin_seeded_read(&lists.0).await?;
    let mut summaries = all_summaries_in(&transaction).await?;
    let memberships = storage::memberships(&transaction).await?;
    transaction.commit().await?;
    summaries.sort_by(compare_recency);
    let cutoff = CooldownCutoff::current();
    let ranks: Vec<_> = summaries.iter().map(WatchlistRank::from).collect();
    let by_id: HashMap<_, _> = summaries.iter().map(|s| (s.watchlist.id, s)).collect();
    let lineups = configured
        .into_iter()
        .map(|entry| RankedLineup::build(entry, &ranks, &memberships, &cutoff).into_lineup(&by_id))
        .collect();
    Ok(LineupManagementData {
        lineups,
        watchlists: summaries,
    })
}

pub async fn read_lineups(lists: &Watchlists) -> Result<Vec<Lineup>, DbErr> {
    Ok(read_lineup_management(lists).await?.lineups)
}

pub async fn read_lineup_overviews(lists: &Watchlists) -> Result<Vec<LineupOverview>, DbErr> {
    let (transaction, configured) = storage::begin_seeded_read(&lists.0).await?;
    let custom_counts =
        storage::custom_lineup_overview_counts(&transaction, &CooldownCutoff::current()).await?;
    transaction.commit().await?;
    Ok(configured
        .into_iter()
        .map(|entry| match entry {
            storage::StoredLineup::System {
                identity,
                system_key,
            } => LineupOverview::System {
                identity,
                system_key,
            },
            storage::StoredLineup::Custom { identity } => {
                let (configured_count, eligible_count) =
                    custom_counts.get(&identity.id).copied().unwrap_or((0, 0));
                LineupOverview::Custom {
                    identity,
                    configured_count,
                    eligible_count,
                }
            }
        })
        .collect())
}

pub async fn read_lineup(
    lists: &Watchlists,
    reference: LineupReference,
) -> Result<Option<Lineup>, DbErr> {
    if let LineupReference::Custom(id) = reference {
        return read_custom_lineup(lists, id, false)
            .await
            .map(|lineup| lineup.map(Lineup::Custom));
    }
    let (transaction, configured) = storage::begin_seeded_read(&lists.0).await?;
    let Some(entry) = configured
        .into_iter()
        .find(|entry| entry.reference() == reference)
    else {
        transaction.commit().await?;
        return Ok(None);
    };
    let ranks = WatchlistRank::load_sorted(&transaction).await?;
    let ranked = RankedLineup::build(entry, &ranks, &HashMap::new(), &CooldownCutoff::current());
    let shown: HashSet<i64> = ranked
        .configured
        .iter()
        .chain(&ranked.eligible)
        .copied()
        .collect();
    let headers: Vec<_> = ranks
        .iter()
        .filter(|r| shown.contains(&r.watchlist.id))
        .map(|r| r.watchlist.clone())
        .collect();
    let ids: Vec<_> = headers.iter().map(|h| h.id).collect();
    let summaries = hydrate(&transaction, headers, &ids).await?;
    transaction.commit().await?;
    let by_id: HashMap<_, _> = summaries.iter().map(|s| (s.watchlist.id, s)).collect();
    Ok(Some(ranked.into_lineup(&by_id)))
}

pub(crate) async fn read_custom_lineup_eligible(
    lists: &Watchlists,
    id: i64,
) -> Result<Option<CustomLineup>, DbErr> {
    read_custom_lineup(lists, id, true).await
}

pub(crate) async fn read_custom_lineup_identity(
    lists: &Watchlists,
    id: i64,
) -> Result<Option<lineups::Model>, DbErr> {
    storage::custom_lineup_by_id(&lists.0, id).await
}

pub(crate) async fn read_custom_lineup_edit_state(
    lists: &Watchlists,
    id: i64,
) -> Result<Option<(lineups::Model, Vec<i64>)>, DbErr> {
    let transaction = lists.0.begin().await?;
    let Some(identity) = storage::custom_lineup_by_id(&transaction, id).await? else {
        transaction.commit().await?;
        return Ok(None);
    };
    let member_ids = storage::memberships_for_lineup(&transaction, id).await?;
    transaction.commit().await?;
    Ok(Some((identity, member_ids)))
}

async fn read_custom_lineup(
    lists: &Watchlists,
    id: i64,
    eligible_only: bool,
) -> Result<Option<CustomLineup>, DbErr> {
    if id <= 0 {
        return Ok(None);
    }
    let transaction = lists.0.begin().await?;
    let Some(identity) = storage::custom_lineup_by_id(&transaction, id).await? else {
        transaction.commit().await?;
        return Ok(None);
    };
    let cutoff = CooldownCutoff::current();
    let mut headers = storage::custom_lineup_member_watchlists(
        &transaction,
        id,
        eligible_only.then_some(&cutoff),
    )
    .await?;
    headers.sort_by(WatchlistRecord::compare_recency);
    let ids: Vec<_> = headers.iter().map(|h| h.id).collect();
    let summaries = hydrate(&transaction, headers, &ids).await?;
    transaction.commit().await?;
    if eligible_only {
        return Ok(Some(CustomLineup {
            identity,
            configured_watchlists: Vec::new(),
            eligible_watchlists: summaries,
        }));
    }
    let eligible_watchlists = summaries
        .iter()
        .filter(|summary| summary.eligible() && !summary.watchlist.is_cooling_down(&cutoff))
        .cloned()
        .collect();
    Ok(Some(CustomLineup {
        identity,
        configured_watchlists: summaries,
        eligible_watchlists,
    }))
}
