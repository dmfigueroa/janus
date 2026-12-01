//! Lineup domain model and SQLite reads shared by Watch Now and MCP.

mod storage;

use crate::features::watchlists::{
    MediaType, WatchlistSummary, Watchlists, all_summaries_in, compare_recency,
};
use sea_orm::{DbErr, TransactionTrait};
use std::collections::{HashMap, HashSet};

/// Closed set of automatic lineup keys matching v1 `lineupSystemKeys`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SystemLineupKey {
    Movie,
    Television,
    Game,
    Book,
    Comic,
}

impl SystemLineupKey {
    pub const ALL: [Self; 5] = [
        Self::Movie,
        Self::Television,
        Self::Game,
        Self::Book,
        Self::Comic,
    ];

    /// First-use automatic lineups in v1's seeded rank order (`0..=4`).
    pub const DEFAULTS: [(Self, &'static str); 5] = [
        (Self::Movie, "Movies"),
        (Self::Television, "TV"),
        (Self::Game, "Games"),
        (Self::Book, "Books"),
        (Self::Comic, "Comics"),
    ];

    pub fn all_as_str() -> [&'static str; 5] {
        Self::ALL.map(Self::as_str)
    }

    pub fn for_media_type(media_type: MediaType) -> Self {
        match media_type {
            MediaType::Movie => Self::Movie,
            MediaType::Episode | MediaType::Anime => Self::Television,
            MediaType::Game => Self::Game,
            MediaType::Book => Self::Book,
            MediaType::Comic | MediaType::Manga => Self::Comic,
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "movie" => Self::Movie,
            "television" => Self::Television,
            "game" => Self::Game,
            "book" => Self::Book,
            "comic" => Self::Comic,
            _ => return None,
        })
    }

    pub fn from_stored(value: &str) -> Result<Self, DbErr> {
        Self::parse(value)
            .ok_or_else(|| DbErr::Custom(format!("Unsupported system lineup key: {value}")))
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Television => "television",
            Self::Game => "game",
            Self::Book => "book",
            Self::Comic => "comic",
        }
    }
}

/// Stable reference identifying either an automatic or custom lineup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineupReference {
    System(SystemLineupKey),
    Custom(i64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineupIdentity {
    pub id: i64,
    pub name: String,
    pub enabled: bool,
    pub rank: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SystemLineup {
    pub identity: LineupIdentity,
    pub system_key: SystemLineupKey,
    pub eligible_watchlists: Vec<WatchlistSummary>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CustomLineup {
    pub identity: LineupIdentity,
    pub configured_watchlists: Vec<WatchlistSummary>,
    pub eligible_watchlists: Vec<WatchlistSummary>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lineup {
    System(SystemLineup),
    Custom(CustomLineup),
}

impl Lineup {
    pub fn identity(&self) -> &LineupIdentity {
        match self {
            Self::System(lineup) => &lineup.identity,
            Self::Custom(lineup) => &lineup.identity,
        }
    }

    pub fn reference(&self) -> LineupReference {
        match self {
            Self::System(lineup) => LineupReference::System(lineup.system_key),
            Self::Custom(lineup) => LineupReference::Custom(lineup.identity.id),
        }
    }

    pub fn eligible_watchlists(&self) -> &[WatchlistSummary] {
        match self {
            Self::System(lineup) => &lineup.eligible_watchlists,
            Self::Custom(lineup) => &lineup.eligible_watchlists,
        }
    }

    pub fn is_visible_on_watch_now(&self) -> bool {
        self.identity().enabled && !self.eligible_watchlists().is_empty()
    }
}

/// Reads all configured lineups in display order (`rank ASC`) with summaries
/// ordered by the shared global rotation.
///
/// # Errors
///
/// Returns [`DbErr`] when seeding, database reads, or stored-value decoding fails.
pub async fn read_lineups(lists: &Watchlists) -> Result<Vec<Lineup>, DbErr> {
    storage::ensure_system_lineups_seeded(&lists.0).await?;
    let transaction = lists.0.begin().await?;
    let mut summaries = all_summaries_in(&transaction).await?;
    let configured = storage::configured_lineups(&transaction).await?;
    let memberships = storage::memberships(&transaction).await?;
    transaction.commit().await?;
    summaries.sort_by(compare_recency);
    Ok(configured
        .into_iter()
        .map(|entry| build_lineup(entry, &summaries, &memberships))
        .collect())
}

/// Reads one automatic or custom lineup by reference.
///
/// # Errors
///
/// Returns [`DbErr`] when seeding, database reads, or stored-value decoding fails.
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
        .find(|entry| matches_reference(entry, reference))
    else {
        transaction.commit().await?;
        return Ok(None);
    };
    let mut summaries = all_summaries_in(&transaction).await?;
    let memberships = match entry {
        storage::StoredLineup::System { .. } => HashMap::new(),
        storage::StoredLineup::Custom { .. } => storage::memberships(&transaction).await?,
    };
    transaction.commit().await?;
    summaries.sort_by(compare_recency);
    Ok(Some(build_lineup(entry, &summaries, &memberships)))
}

fn matches_reference(entry: &storage::StoredLineup, reference: LineupReference) -> bool {
    match (entry, reference) {
        (storage::StoredLineup::System { system_key, .. }, LineupReference::System(key)) => {
            *system_key == key
        }
        (storage::StoredLineup::Custom { identity }, LineupReference::Custom(id)) => {
            identity.id == id
        }
        _ => false,
    }
}

fn build_lineup(
    entry: storage::StoredLineup,
    summaries: &[WatchlistSummary],
    memberships: &HashMap<i64, HashSet<i64>>,
) -> Lineup {
    match entry {
        storage::StoredLineup::System {
            identity,
            system_key,
        } => {
            let eligible_watchlists = summaries
                .iter()
                .filter(|summary| is_eligible_system_watchlist(summary, system_key))
                .cloned()
                .collect();
            Lineup::System(SystemLineup {
                identity,
                system_key,
                eligible_watchlists,
            })
        }
        storage::StoredLineup::Custom { identity } => {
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
                .filter(|summary| is_eligible_watchlist(summary))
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

fn is_eligible_watchlist(summary: &WatchlistSummary) -> bool {
    summary.eligible() && summary.stats.next_unwatched.is_some()
}

fn is_eligible_system_watchlist(summary: &WatchlistSummary, system_key: SystemLineupKey) -> bool {
    summary.eligible()
        && summary
            .stats
            .next_unwatched
            .as_ref()
            .is_some_and(|item| SystemLineupKey::for_media_type(item.media_type) == system_key)
}
