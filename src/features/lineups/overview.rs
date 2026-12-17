use super::storage::{self, StoredLineup};
use super::view::UPCOMING_LIMIT;
use super::{LineupOverview, LineupReference, SystemLineupKey, WatchNowLineup};
use crate::features::watchlists::storage::all_watchlists;
use crate::features::watchlists::{
    CooldownCutoff, MediaType, WatchlistRecord, WatchlistSummary, Watchlists, hydrate,
};
use sea_orm::{ConnectionTrait, DbErr, TransactionTrait};
use std::collections::{HashMap, HashSet};

pub async fn read_watch_now(lists: &Watchlists) -> Result<Vec<WatchNowLineup>, DbErr> {
    storage::ensure_system_lineups_seeded(&lists.0).await?;
    let transaction = lists.0.begin().await?;
    let configured = storage::configured_lineups(&transaction).await?;
    let memberships = storage::memberships(&transaction).await?;
    let ready = ready_watchlists(&transaction, |_| true).await?;
    let visible = visible_with_eligible(configured, &ready, &memberships);
    let first_ids = first_eligible_ids(&visible);
    let summaries = hydrate(&transaction, ready.headers, &first_ids).await?;
    transaction.commit().await?;
    Ok(assemble_watch_now(visible, summaries))
}

pub async fn read_lineup_overviews(lists: &Watchlists) -> Result<Vec<LineupOverview>, DbErr> {
    storage::ensure_system_lineups_seeded(&lists.0).await?;
    let transaction = lists.0.begin().await?;
    let configured = storage::configured_lineups(&transaction).await?;
    let memberships = storage::memberships(&transaction).await?;
    let ready_ids = ready_ids_for_members(&transaction, &memberships).await?;
    transaction.commit().await?;
    Ok(configured
        .into_iter()
        .map(|entry| overview_from_entry(entry, &memberships, &ready_ids))
        .collect())
}

struct ReadyWatchlist {
    id: i64,
    next_media_type: MediaType,
}

struct ReadyWatchlists {
    headers: Vec<WatchlistRecord>,
    ready_by_recency: Vec<ReadyWatchlist>,
}

async fn ready_watchlists<C: ConnectionTrait>(
    database: &C,
    wanted: impl Fn(i64) -> bool,
) -> Result<ReadyWatchlists, DbErr> {
    let cutoff = CooldownCutoff::read(database).await?;
    let mut headers = all_watchlists(database).await?;
    headers.sort_by(WatchlistRecord::compare_recency);
    let candidate_ids = candidate_ids(&headers, &cutoff, wanted);
    let mut media_types = storage::next_unwatched_media_types(database, &candidate_ids).await?;
    let ready_by_recency = candidate_ids
        .into_iter()
        .filter_map(|id| {
            Some(ReadyWatchlist {
                id,
                next_media_type: media_types.remove(&id)?,
            })
        })
        .collect();
    Ok(ReadyWatchlists {
        headers,
        ready_by_recency,
    })
}

fn candidate_ids(
    headers: &[WatchlistRecord],
    cutoff: &CooldownCutoff,
    wanted: impl Fn(i64) -> bool,
) -> Vec<i64> {
    headers
        .iter()
        .filter(|header| {
            wanted(header.id) && !header.is_paused() && !header.is_cooling_down(cutoff)
        })
        .map(|header| header.id)
        .collect()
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
        .filter(|watchlist| belongs_to_lineup(entry, watchlist, memberships))
        .map(|watchlist| watchlist.id)
        .collect()
}

fn belongs_to_lineup(
    entry: &StoredLineup,
    watchlist: &ReadyWatchlist,
    memberships: &HashMap<i64, HashSet<i64>>,
) -> bool {
    match entry {
        StoredLineup::System { system_key, .. } => {
            SystemLineupKey::for_media_type(watchlist.next_media_type) == *system_key
        }
        StoredLineup::Custom { identity } => memberships
            .get(&identity.id)
            .is_some_and(|members| members.contains(&watchlist.id)),
    }
}

fn first_eligible_ids(visible: &[(StoredLineup, Vec<i64>)]) -> Vec<i64> {
    let mut seen = HashSet::new();
    visible
        .iter()
        .flat_map(|(_, eligible)| eligible.iter().take(UPCOMING_LIMIT).copied())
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
        .take(UPCOMING_LIMIT)
        .filter_map(|id| summaries_by_id.get(id).cloned())
        .collect();
    let (reference, name) = match entry {
        StoredLineup::System {
            identity,
            system_key,
        } => (LineupReference::System(system_key), identity.name),
        StoredLineup::Custom { identity } => (LineupReference::Custom(identity.id), identity.name),
    };
    WatchNowLineup {
        reference,
        name,
        eligible_count: eligible.len(),
        first_eligible,
    }
}

async fn ready_ids_for_members<C: ConnectionTrait>(
    database: &C,
    memberships: &HashMap<i64, HashSet<i64>>,
) -> Result<HashSet<i64>, DbErr> {
    let member_ids = memberships
        .values()
        .flatten()
        .copied()
        .collect::<HashSet<_>>();
    if member_ids.is_empty() {
        return Ok(HashSet::new());
    }
    let ready = ready_watchlists(database, |id| member_ids.contains(&id)).await?;
    Ok(ready
        .ready_by_recency
        .into_iter()
        .map(|watchlist| watchlist.id)
        .collect())
}

fn overview_from_entry(
    entry: StoredLineup,
    memberships: &HashMap<i64, HashSet<i64>>,
    ready_ids: &HashSet<i64>,
) -> LineupOverview {
    match entry {
        StoredLineup::System {
            identity,
            system_key,
        } => LineupOverview::System {
            identity,
            system_key,
        },
        StoredLineup::Custom { identity } => {
            let members = memberships.get(&identity.id);
            LineupOverview::Custom {
                configured_count: members.map_or(0, HashSet::len),
                eligible_count: members.map_or(0, |members| {
                    members.iter().filter(|id| ready_ids.contains(id)).count()
                }),
                identity,
            }
        }
    }
}
