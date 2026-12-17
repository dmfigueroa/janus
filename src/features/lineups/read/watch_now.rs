use super::super::WatchNowLineup;
use super::super::eligibility;
use super::super::model::watch_now::PREVIEW_LIMIT;
use super::super::storage::{self, StoredLineup};
use crate::features::watchlists::{
    ReadyWatchlists, WatchlistSummary, Watchlists, ready_watchlists,
};
use sea_orm::{DbErr, TransactionTrait};
use std::collections::{HashMap, HashSet};

pub async fn read_watch_now(lists: &Watchlists) -> Result<Vec<WatchNowLineup>, DbErr> {
    storage::ensure_system_lineups_seeded(&lists.0).await?;
    let transaction = lists.0.begin().await?;
    let configured = storage::configured_lineups(&transaction).await?;
    let memberships = storage::memberships(&transaction).await?;
    let ready = ready_watchlists(&transaction, None).await?;
    let visible = visible_with_eligible(configured, &ready, &memberships);
    let first_ids = first_eligible_ids(&visible);
    let summaries = ready.summaries_for(&transaction, &first_ids).await?;
    transaction.commit().await?;
    Ok(assemble_watch_now(visible, summaries))
}

fn visible_with_eligible(
    configured: Vec<StoredLineup>,
    ready: &ReadyWatchlists,
    memberships: &HashMap<i64, HashSet<i64>>,
) -> Vec<(StoredLineup, Vec<i64>)> {
    configured
        .into_iter()
        .filter(|entry| entry.identity().enabled)
        .filter_map(|entry| {
            let eligible = eligible_ids_for(&entry, ready, memberships);
            (!eligible.is_empty()).then_some((entry, eligible))
        })
        .collect()
}

fn eligible_ids_for(
    entry: &StoredLineup,
    ready: &ReadyWatchlists,
    memberships: &HashMap<i64, HashSet<i64>>,
) -> Vec<i64> {
    ready
        .ready_by_recency
        .iter()
        .filter(|watchlist| {
            eligibility::accepts(entry, watchlist.id, watchlist.next_media_type, memberships)
        })
        .map(|watchlist| watchlist.id)
        .collect()
}

fn first_eligible_ids(visible: &[(StoredLineup, Vec<i64>)]) -> Vec<i64> {
    let mut seen = HashSet::new();
    visible
        .iter()
        .flat_map(|(_, eligible)| eligible.iter().take(PREVIEW_LIMIT).copied())
        .filter(|id| seen.insert(*id))
        .collect()
}

fn assemble_watch_now(
    visible: Vec<(StoredLineup, Vec<i64>)>,
    summaries: Vec<WatchlistSummary>,
) -> Vec<WatchNowLineup> {
    let summaries_by_id = summaries
        .into_iter()
        .map(|summary| (summary.watchlist.id, summary))
        .collect::<HashMap<_, _>>();
    visible
        .into_iter()
        .map(|(entry, eligible)| watch_now_lineup(entry, &eligible, &summaries_by_id))
        .collect()
}

fn watch_now_lineup(
    entry: StoredLineup,
    eligible: &[i64],
    summaries_by_id: &HashMap<i64, WatchlistSummary>,
) -> WatchNowLineup {
    let first_eligible = eligible
        .iter()
        .take(PREVIEW_LIMIT)
        .filter_map(|id| summaries_by_id.get(id).cloned())
        .collect();
    let reference = entry.reference();
    let name = entry.identity().name.clone();
    WatchNowLineup {
        reference,
        name,
        eligible_count: eligible.len(),
        first_eligible,
    }
}
