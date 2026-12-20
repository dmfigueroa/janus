mod rotation;

use crate::database::entities::lineups;
use crate::features::lineups::storage::{self, StoredLineup};
use crate::features::watchlists::{
    CooldownCutoff, WatchlistRank, WatchlistSummary, Watchlists, summaries_by_ids,
};
use rotation::RotationQueue;
use sea_orm::DbErr;
use std::collections::{HashMap, HashSet};
use std::{fmt, str::FromStr};

pub use crate::database::entities::system_lineup_key::SystemLineupKey;

pub(crate) const FEATURED_LIMIT: usize = 3;
pub(crate) const UPCOMING_LIMIT: usize = 6;

pub(crate) fn watch_now_key(reference: LineupReference) -> String {
    match reference {
        LineupReference::System(key) => format!("system-{}", key.as_str()),
        LineupReference::Custom(id) => format!("custom-{id}"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineupReference {
    System(SystemLineupKey),
    Custom(i64),
}

impl fmt::Display for LineupReference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::System(key) => write!(f, "system:{}", key.as_str()),
            Self::Custom(id) => write!(f, "custom:{id}"),
        }
    }
}

impl FromStr for LineupReference {
    type Err = &'static str;

    fn from_str(token: &str) -> Result<Self, Self::Err> {
        let trimmed = token.trim();
        if let Some(key) = trimmed.strip_prefix("system:") {
            return SystemLineupKey::parse(key)
                .map(Self::System)
                .ok_or("Invalid lineup reference.");
        }
        trimmed
            .strip_prefix("custom:")
            .filter(|raw| raw.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|raw| raw.parse::<i64>().ok())
            .filter(|&id| id > 0)
            .map(Self::Custom)
            .ok_or("Invalid lineup reference.")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SystemLineup {
    pub identity: lineups::Model,
    pub system_key: SystemLineupKey,
    pub eligible_watchlists: Vec<WatchlistSummary>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CustomLineup {
    pub identity: lineups::Model,
    pub configured_watchlists: Vec<WatchlistSummary>,
    pub eligible_watchlists: Vec<WatchlistSummary>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lineup {
    System(SystemLineup),
    Custom(CustomLineup),
}

impl Lineup {
    pub fn identity(&self) -> &lineups::Model {
        match self {
            Self::System(l) => &l.identity,
            Self::Custom(l) => &l.identity,
        }
    }
    pub fn reference(&self) -> LineupReference {
        match self {
            Self::System(l) => LineupReference::System(l.system_key),
            Self::Custom(l) => LineupReference::Custom(l.identity.id),
        }
    }
    pub fn eligible_watchlists(&self) -> &[WatchlistSummary] {
        match self {
            Self::System(l) => &l.eligible_watchlists,
            Self::Custom(l) => &l.eligible_watchlists,
        }
    }
    pub fn is_visible_on_watch_now(&self) -> bool {
        self.identity().enabled && !self.eligible_watchlists().is_empty()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LineupManagementData {
    pub lineups: Vec<Lineup>,
    pub watchlists: Vec<WatchlistSummary>,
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

#[derive(Clone, Debug, PartialEq)]
pub enum WatchNow {
    Empty,
    Stage(StagedLineup),
    Picker(Vec<LineupPreview>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct StagedLineup {
    pub identity: lineups::Model,
    pub reference: LineupReference,
    pub next_up: Vec<WatchlistSummary>,
    pub has_more: bool,
    pub other_lineups_visible: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LineupPreview {
    pub identity: lineups::Model,
    pub reference: LineupReference,
    pub eligible_count: usize,
    pub next_up: Vec<WatchlistSummary>,
}

impl WatchNow {
    pub async fn load(lists: &Watchlists, selected_key: Option<&str>) -> Result<Self, DbErr> {
        let (transaction, configured) = storage::begin_seeded_read(&lists.0).await?;
        let cutoff = CooldownCutoff::current();
        let mut queues = RotationQueue::load_all(&transaction, &cutoff, UPCOMING_LIMIT).await?;
        let mut visible: Vec<_> = configured
            .into_iter()
            .filter(|entry| entry.identity().enabled)
            .filter_map(|entry| {
                queues
                    .remove(&entry.identity().id)
                    .map(|queue| (entry, queue))
            })
            .collect();
        let watch_now = if visible.is_empty() {
            Self::Empty
        } else if let Some(index) = selected_key.map(str::trim).and_then(|key| {
            visible
                .iter()
                .position(|(entry, _)| watch_now_key(entry.reference()) == key)
        }) {
            let other_lineups_visible = visible.len() > 1;
            let (entry, queue) = visible.swap_remove(index);
            Self::Stage(StagedLineup {
                identity: entry.identity().clone(),
                reference: entry.reference(),
                next_up: summaries_by_ids(&transaction, &queue.watchlist_ids).await?,
                has_more: queue.eligible_count > UPCOMING_LIMIT,
                other_lineups_visible,
            })
        } else if let [(entry, queue)] = visible.as_slice() {
            Self::Stage(StagedLineup {
                identity: entry.identity().clone(),
                reference: entry.reference(),
                next_up: summaries_by_ids(&transaction, &queue.watchlist_ids).await?,
                has_more: queue.eligible_count > UPCOMING_LIMIT,
                other_lineups_visible: false,
            })
        } else {
            for (_, queue) in &mut visible {
                queue.watchlist_ids.truncate(FEATURED_LIMIT);
            }
            let mut shown: Vec<_> = visible
                .iter()
                .flat_map(|(_, q)| &q.watchlist_ids)
                .copied()
                .collect();
            shown.sort_unstable();
            shown.dedup();
            let summaries = summaries_by_ids(&transaction, &shown).await?;
            let by_id: HashMap<_, _> = summaries.iter().map(|s| (s.watchlist.id, s)).collect();
            Self::Picker(
                visible
                    .into_iter()
                    .map(|(entry, queue)| {
                        let reference = entry.reference();
                        let (StoredLineup::System { identity, .. }
                        | StoredLineup::Custom { identity }) = entry;
                        LineupPreview {
                            identity,
                            reference,
                            eligible_count: queue.eligible_count,
                            next_up: queue
                                .watchlist_ids
                                .iter()
                                .filter_map(|id| by_id.get(id).map(|s| (*s).clone()))
                                .collect(),
                        }
                    })
                    .collect(),
            )
        };
        transaction.commit().await?;
        Ok(watch_now)
    }
}

pub(super) struct RankedLineup {
    entry: StoredLineup,
    pub configured: Vec<i64>,
    pub eligible: Vec<i64>,
}

impl RankedLineup {
    pub(super) fn build(
        entry: StoredLineup,
        ranks: &[WatchlistRank],
        memberships: &HashMap<i64, HashSet<i64>>,
        cutoff: &CooldownCutoff,
    ) -> Self {
        let rotating: Vec<_> = ranks
            .iter()
            .filter(|r| {
                r.next_media_type.is_some()
                    && !r.watchlist.is_paused()
                    && !r.watchlist.is_cooling_down(cutoff)
            })
            .collect();
        let (configured, eligible) = match &entry {
            StoredLineup::System { system_key, .. } => (
                Vec::new(),
                rotating
                    .iter()
                    .filter(|r| {
                        r.next_media_type
                            .is_some_and(|m| SystemLineupKey::for_media_type(m) == *system_key)
                    })
                    .map(|r| r.watchlist.id)
                    .collect(),
            ),
            StoredLineup::Custom { identity } => {
                let members = memberships.get(&identity.id);
                let has = |r: &&WatchlistRank| members.is_some_and(|m| m.contains(&r.watchlist.id));
                (
                    ranks.iter().filter(has).map(|r| r.watchlist.id).collect(),
                    rotating
                        .iter()
                        .copied()
                        .filter(has)
                        .map(|r| r.watchlist.id)
                        .collect(),
                )
            }
        };
        Self {
            entry,
            configured,
            eligible,
        }
    }

    pub(super) fn into_lineup(self, summaries: &HashMap<i64, &WatchlistSummary>) -> Lineup {
        let map_ids = |ids: &[i64]| {
            ids.iter()
                .filter_map(|id| summaries.get(id).map(|s| (*s).clone()))
                .collect()
        };
        let eligible_watchlists = map_ids(&self.eligible);
        match self.entry {
            StoredLineup::System {
                identity,
                system_key,
            } => Lineup::System(SystemLineup {
                identity,
                system_key,
                eligible_watchlists,
            }),
            StoredLineup::Custom { identity } => Lineup::Custom(CustomLineup {
                identity,
                configured_watchlists: map_ids(&self.configured),
                eligible_watchlists,
            }),
        }
    }
}

#[cfg(test)]
#[path = "ranked_tests.rs"]
mod ranked_tests;
