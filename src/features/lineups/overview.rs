use super::storage::{self, StoredLineup};
use super::view::UPCOMING_LIMIT;
use super::{LineupReference, SystemLineupKey};
use crate::database::entities::lineups;
use crate::features::watchlists::storage::all_watchlists;
use crate::features::watchlists::{
    CooldownCutoff, MediaType, WatchlistRecord, WatchlistSummary, Watchlists, hydrate,
};
use sea_orm::{ConnectionTrait, DbErr, TransactionTrait};
use std::collections::{HashMap, HashSet};

/// A lineup Watch Now shows: enabled and with at least one eligible watchlist.
/// `leading` holds summaries for only the first eligible watchlists the page renders.
#[derive(Clone, Debug, PartialEq)]
pub struct WatchNowLineup {
    pub reference: LineupReference,
    pub name: String,
    pub eligible_count: usize,
    pub leading: Vec<WatchlistSummary>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineupOverview {
    System {
        identity: lineups::Model,
        system_key: SystemLineupKey,
    },
    Custom {
        identity: lineups::Model,
        configured_count: usize,
        eligible_count: usize,
    },
}

impl LineupOverview {
    pub fn identity(&self) -> &lineups::Model {
        match self {
            Self::System { identity, .. } | Self::Custom { identity, .. } => identity,
        }
    }

    pub fn reference(&self) -> LineupReference {
        match self {
            Self::System { system_key, .. } => LineupReference::System(*system_key),
            Self::Custom { identity, .. } => LineupReference::Custom(identity.id),
        }
    }
}

pub async fn read_watch_now(lists: &Watchlists) -> Result<Vec<WatchNowLineup>, DbErr> {
    storage::ensure_system_lineups_seeded(&lists.0).await?;
    let transaction = lists.0.begin().await?;
    let configured = storage::configured_lineups(&transaction).await?;
    let memberships = storage::memberships(&transaction).await?;
    let ready = ready_watchlists(&transaction, |_| true).await?;
    let visible = configured
        .into_iter()
        .filter(|entry| entry.identity().enabled)
        .filter_map(|entry| {
            let eligible = ready
                .ready_by_recency
                .iter()
                .filter(|watchlist| match &entry {
                    StoredLineup::System { system_key, .. } => {
                        SystemLineupKey::for_media_type(watchlist.next_media_type) == *system_key
                    }
                    StoredLineup::Custom { identity } => memberships
                        .get(&identity.id)
                        .is_some_and(|members| members.contains(&watchlist.id)),
                })
                .map(|watchlist| watchlist.id)
                .collect::<Vec<_>>();
            (!eligible.is_empty()).then_some((entry, eligible))
        })
        .collect::<Vec<_>>();
    let mut seen = HashSet::new();
    let leading_ids = visible
        .iter()
        .flat_map(|(_, eligible)| eligible.iter().take(UPCOMING_LIMIT).copied())
        .filter(|id| seen.insert(*id))
        .collect::<Vec<_>>();
    let summaries = hydrate(&transaction, ready.headers, &leading_ids).await?;
    transaction.commit().await?;
    let summaries_by_id = summaries
        .into_iter()
        .map(|summary| (summary.watchlist.id, summary))
        .collect::<HashMap<_, _>>();
    Ok(visible
        .into_iter()
        .map(|(entry, eligible)| {
            let leading = eligible
                .iter()
                .take(UPCOMING_LIMIT)
                .filter_map(|id| summaries_by_id.get(id).cloned())
                .collect();
            let (reference, identity) = match entry {
                StoredLineup::System {
                    identity,
                    system_key,
                } => (LineupReference::System(system_key), identity),
                StoredLineup::Custom { identity } => {
                    (LineupReference::Custom(identity.id), identity)
                }
            };
            WatchNowLineup {
                reference,
                name: identity.name,
                eligible_count: eligible.len(),
                leading,
            }
        })
        .collect())
}

pub async fn read_lineup_overviews(lists: &Watchlists) -> Result<Vec<LineupOverview>, DbErr> {
    storage::ensure_system_lineups_seeded(&lists.0).await?;
    let transaction = lists.0.begin().await?;
    let configured = storage::configured_lineups(&transaction).await?;
    let memberships = storage::memberships(&transaction).await?;
    let member_ids = memberships
        .values()
        .flatten()
        .copied()
        .collect::<HashSet<_>>();
    let ready_ids = if member_ids.is_empty() {
        HashSet::new()
    } else {
        ready_watchlists(&transaction, |id| member_ids.contains(&id))
            .await?
            .ready_by_recency
            .into_iter()
            .map(|watchlist| watchlist.id)
            .collect()
    };
    transaction.commit().await?;
    Ok(configured
        .into_iter()
        .map(|entry| match entry {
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
        })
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
    let candidate_ids = headers
        .iter()
        .filter(|header| {
            wanted(header.id) && !header.is_paused() && !header.is_cooling_down(&cutoff)
        })
        .map(|header| header.id)
        .collect::<Vec<_>>();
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
