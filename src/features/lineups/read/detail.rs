use super::super::eligibility;
use super::super::storage::{self, StoredLineup};
use super::super::{
    CustomLineup, Lineup, LineupManagementData, LineupReference, SystemLineup, SystemLineupKey,
};
use crate::features::watchlists::{
    CooldownCutoff, WatchlistSummary, Watchlists, all_summaries_in, compare_recency,
};
use sea_orm::{DbErr, TransactionTrait};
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
    let lineups = configured
        .into_iter()
        .map(|entry| build_lineup(entry, &summaries, &memberships, &cutoff))
        .collect();
    Ok(LineupManagementData {
        lineups,
        watchlists: summaries,
    })
}

pub async fn read_lineups(lists: &Watchlists) -> Result<Vec<Lineup>, DbErr> {
    Ok(read_lineup_management(lists).await?.lineups)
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
        .find(|entry| entry.matches_reference(reference))
    else {
        transaction.commit().await?;
        return Ok(None);
    };
    let mut summaries = all_summaries_in(&transaction).await?;
    let cutoff = CooldownCutoff::read(&transaction).await?;
    let memberships = match &entry {
        StoredLineup::System { .. } => HashMap::new(),
        StoredLineup::Custom { .. } => storage::memberships(&transaction).await?,
    };
    transaction.commit().await?;
    summaries.sort_by(compare_recency);
    Ok(Some(build_lineup(entry, &summaries, &memberships, &cutoff)))
}

fn build_lineup(
    entry: StoredLineup,
    summaries: &[WatchlistSummary],
    memberships: &HashMap<i64, HashSet<i64>>,
    cutoff: &CooldownCutoff,
) -> Lineup {
    match entry {
        StoredLineup::System {
            identity,
            system_key,
        } => {
            let eligible_watchlists = summaries
                .iter()
                .filter(|summary| is_eligible_system_watchlist(summary, system_key, cutoff))
                .cloned()
                .collect();
            Lineup::System(SystemLineup {
                identity,
                system_key,
                eligible_watchlists,
            })
        }
        StoredLineup::Custom { identity } => {
            let member_ids = memberships.get(&identity.id);
            let configured_watchlists = summaries
                .iter()
                .filter(|summary| {
                    member_ids.is_some_and(|members| members.contains(&summary.watchlist.id))
                })
                .cloned()
                .collect::<Vec<_>>();
            let eligible_watchlists = configured_watchlists
                .iter()
                .filter(|summary| is_eligible_watchlist(summary, cutoff))
                .cloned()
                .collect();
            Lineup::Custom(CustomLineup {
                identity,
                configured_watchlists,
                eligible_watchlists,
            })
        }
    }
}

fn is_eligible_watchlist(summary: &WatchlistSummary, cutoff: &CooldownCutoff) -> bool {
    summary.eligible()
        && summary.stats.next_unwatched.is_some()
        && summary.watchlist.is_rotation_candidate(cutoff)
}

fn is_eligible_system_watchlist(
    summary: &WatchlistSummary,
    system_key: SystemLineupKey,
    cutoff: &CooldownCutoff,
) -> bool {
    is_eligible_watchlist(summary, cutoff)
        && summary
            .stats
            .next_unwatched
            .as_ref()
            .is_some_and(|item| eligibility::accepts_system_summary(system_key, item.media_type))
}
