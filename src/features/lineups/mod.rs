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

use crate::features::watchlists::{
    CooldownCutoff, WatchlistRank, WatchlistSummary, Watchlists, all_summaries_in, compare_recency,
    hydrate,
};
use model::ranked::RankedLineup;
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
            RankedLineup::build(entry, &ranks, &memberships, &cutoff).into_lineup(&summaries_by_id)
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

pub async fn read_lineup_overviews(lists: &Watchlists) -> Result<Vec<LineupOverview>, DbErr> {
    storage::ensure_system_lineups_seeded(&lists.0).await?;
    let transaction = lists.0.begin().await?;
    let ranks = WatchlistRank::load_sorted(&transaction).await?;
    let cutoff = CooldownCutoff::read(&transaction).await?;
    let configured = storage::configured_lineups(&transaction).await?;
    let memberships = storage::memberships(&transaction).await?;
    transaction.commit().await?;
    Ok(configured
        .into_iter()
        .map(|entry| RankedLineup::build(entry, &ranks, &memberships, &cutoff).into_overview())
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
    let ranks = WatchlistRank::load_sorted(&transaction).await?;
    let cutoff = CooldownCutoff::read(&transaction).await?;
    let memberships = match entry {
        storage::StoredLineup::System { .. } => HashMap::new(),
        storage::StoredLineup::Custom { .. } => storage::memberships(&transaction).await?,
    };
    let ranked = RankedLineup::build(entry, &ranks, &memberships, &cutoff);
    let shown = ranked
        .configured
        .iter()
        .chain(&ranked.eligible)
        .copied()
        .collect();
    let summaries = hydrate_shown(&transaction, &ranks, &shown).await?;
    transaction.commit().await?;
    Ok(Some(ranked.into_lineup(&by_id(&summaries))))
}

async fn hydrate_shown<C: ConnectionTrait>(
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
