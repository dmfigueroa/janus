//! Pure-Rust domain types for the year-in-review read model.

use crate::database::entities::media_type::MediaType;
use crate::features::watchlists::format::{format_count, format_runtime};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WrappedOrigin {
    Live,
    Frozen { frozen_at: String },
}

impl WrappedOrigin {
    pub fn is_frozen(&self) -> bool {
        matches!(self, Self::Frozen { .. })
    }

    pub fn frozen_at(&self) -> Option<&str> {
        match self {
            Self::Live => None,
            Self::Frozen { frozen_at } => Some(frozen_at.as_str()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntakeWork {
    pub canonical_work_key: String,
    pub media_type: MediaType,
    pub added_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletedParentRef {
    pub parent_key: String,
    pub media_type: MediaType,
    pub parent_title: String,
    pub total_items: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaGrainSummary {
    pub movies: usize,
    pub episodes: usize,
    pub distinct_shows: usize,
    pub comic_issues: usize,
    pub distinct_volumes: usize,
    pub books: usize,
    pub games: usize,
    pub anime_episodes: usize,
    pub distinct_anime: usize,
    pub manga_chapters: usize,
    pub distinct_manga: usize,
    pub total_items: usize,
    pub screen_runtime_minutes: i64,
    pub screen_runtime_items: usize,
}

impl MediaGrainSummary {
    pub fn grain_pills(&self) -> Vec<String> {
        let mut pills = Vec::new();
        if self.movies > 0 {
            pills.push(pluralize(self.movies, "movie", "movies"));
        }
        if self.episodes > 0 {
            pills.push(format!(
                "{} · {}",
                pluralize(self.episodes, "episode", "episodes"),
                pluralize(self.distinct_shows, "show", "shows")
            ));
        }
        if self.comic_issues > 0 {
            pills.push(format!(
                "{} · {}",
                pluralize(self.comic_issues, "issue", "issues"),
                pluralize(self.distinct_volumes, "volume", "volumes")
            ));
        }
        if self.books > 0 {
            pills.push(pluralize(self.books, "book", "books"));
        }
        if self.games > 0 {
            pills.push(pluralize(self.games, "game", "games"));
        }
        if self.anime_episodes > 0 {
            pills.push(format!(
                "{} · {}",
                pluralize(self.anime_episodes, "anime ep", "anime eps"),
                pluralize(self.distinct_anime, "series", "series")
            ));
        }
        if self.manga_chapters > 0 {
            pills.push(format!(
                "{} · {}",
                pluralize(self.manga_chapters, "manga ch", "manga chs"),
                pluralize(self.distinct_manga, "series", "series")
            ));
        }
        pills
    }

    pub fn screen_runtime_label(&self) -> String {
        format_runtime(Some(self.screen_runtime_minutes))
    }

    pub fn screen_runtime_days(&self) -> Option<String> {
        (self.screen_runtime_minutes >= 24 * 60)
            .then(|| format!("{:.1} days", self.screen_runtime_minutes as f64 / 1440.0))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediumBreakdown {
    pub media_type: MediaType,
    pub label: String,
    pub unit_count: usize,
    pub distinct_parents: Option<usize>,
    pub grain_label: String,
    pub share_percent: u8,
    pub runtime_minutes: Option<i64>,
}

impl MediumBreakdown {
    pub fn runtime_label(&self) -> String {
        format_runtime(self.runtime_minutes)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonthlyPoint {
    pub month: u8,
    pub short_label: String,
    pub label: String,
    pub count: usize,
    pub height_percent: u8,
    pub is_peak: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EraBucket {
    pub decade: String,
    pub count: usize,
    pub share_percent: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EraHighlight {
    pub dominant_decade: String,
    pub dated_items: usize,
    pub buckets: Vec<EraBucket>,
    pub oldest_title: String,
    pub oldest_year: i32,
    pub newest_title: String,
    pub newest_year: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletedWatchlistHighlight {
    pub watchlist_id: i64,
    pub watchlist_name: String,
    pub total_items: Option<i64>,
    pub completed_on: String,
    pub completed_month: u8,
    pub occurred_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletedShowHighlight {
    pub parent_key: String,
    pub parent_title: String,
    pub media_type: MediaType,
    pub episodes_watched: usize,
    pub total_items: Option<usize>,
    pub completed_on: String,
    pub poster_path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CycleTimeHighlight {
    pub title: String,
    pub parent_title: Option<String>,
    pub media_type: MediaType,
    pub watchlist_name: String,
    pub poster_path: Option<String>,
    pub added_on: String,
    pub watched_on: String,
    pub cycle_days: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchlistCountHighlight {
    pub watchlist_id: i64,
    pub watchlist_name: String,
    pub count: usize,
    pub eventually_completed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PauseDurationHighlight {
    pub watchlist_name: String,
    pub days: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RotationHighlights {
    pub total_skips: usize,
    pub most_skipped: Option<WatchlistCountHighlight>,
    pub total_pauses: usize,
    pub total_resumes: usize,
    pub most_paused: Option<WatchlistCountHighlight>,
    pub longest_pause: Option<PauseDurationHighlight>,
    pub comeback_watchlist: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowMetrics {
    pub intake_count: usize,
    pub throughput_count: usize,
    pub net_backlog_delta: i64,
    pub longest_cycle_time: Option<CycleTimeHighlight>,
    pub rotation: Option<RotationHighlights>,
}

impl FlowMetrics {
    pub fn delta_signed(&self) -> String {
        match self.net_backlog_delta.cmp(&0) {
            std::cmp::Ordering::Greater => format!("+{}", format_count(self.net_backlog_delta)),
            std::cmp::Ordering::Less => format!("-{}", format_count(self.net_backlog_delta.unsigned_abs())),
            std::cmp::Ordering::Equal => "0".to_owned(),
        }
    }

    pub fn delta_verdict(&self) -> &'static str {
        match self.net_backlog_delta.cmp(&0) {
            std::cmp::Ordering::Less => "Backlog shrank",
            std::cmp::Ordering::Greater => "Backlog grew",
            std::cmp::Ordering::Equal => "Queue held steady",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsumedEntry {
    pub canonical_work_key: String,
    pub event_id: i64,
    pub media_type: MediaType,
    pub title: String,
    pub parent_title: Option<String>,
    pub sequence_label: String,
    pub watchlist_id: i64,
    pub watchlist_name: String,
    pub poster_path: Option<String>,
    pub release_date: Option<String>,
    pub release_year: Option<i32>,
    pub runtime_minutes: Option<i64>,
    pub occurred_at: String,
    pub occurred_date_label: String,
    pub occurred_month: u8,
    pub cycle_days: Option<i64>,
}

impl ConsumedEntry {
    pub fn media_label(&self) -> &'static str {
        media_display_label(self.media_type)
    }

    pub fn runtime_label(&self) -> String {
        format_runtime(self.runtime_minutes)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HighlightDeckCard {
    YearOverview,
    MediumsAndRuntime,
    MonthlyCadence,
    ErasByReleaseDate,
    CompletedMilestones,
    QueueFlow,
    LongestCycleTime,
    RotationPulse,
}

impl HighlightDeckCard {
    pub const fn marker_name(self) -> &'static str {
        match self {
            Self::YearOverview => "Overview",
            Self::MediumsAndRuntime => "Mediums and runtime",
            Self::MonthlyCadence => "Monthly cadence",
            Self::ErasByReleaseDate => "Release eras",
            Self::CompletedMilestones => "Completed lists and shows",
            Self::QueueFlow => "Backlog flow",
            Self::LongestCycleTime => "Longest wait cleared",
            Self::RotationPulse => "Rotation pulse",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WrappedReport {
    pub year: i32,
    pub timezone_offset_seconds: i32,
    pub origin: WrappedOrigin,
    pub grain: MediaGrainSummary,
    pub top_mediums: Vec<MediumBreakdown>,
    pub monthly_cadence: Vec<MonthlyPoint>,
    pub peak_month: Option<MonthlyPoint>,
    pub eras: Option<EraHighlight>,
    pub completed_watchlists: Vec<CompletedWatchlistHighlight>,
    pub completed_shows: Vec<CompletedShowHighlight>,
    pub flow: FlowMetrics,
    pub deck_cards: Vec<HighlightDeckCard>,
    pub items: Vec<ConsumedEntry>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BreakdownFilter {
    pub medium: Option<MediaType>,
    pub month: Option<u8>,
    pub query: String,
}

impl BreakdownFilter {
    pub fn is_active(&self) -> bool {
        self.medium.is_some() || self.month.is_some() || !self.query.trim().is_empty()
    }

    pub fn filter_items<'a>(&self, items: &'a [ConsumedEntry]) -> Vec<&'a ConsumedEntry> {
        let needle = self.query.trim().to_ascii_lowercase();
        items
            .iter()
            .filter(|entry| {
                self.medium.is_none_or(|medium| entry.media_type == medium)
                    && self.month.is_none_or(|month| entry.occurred_month == month)
                    && (needle.is_empty()
                        || entry.title.to_ascii_lowercase().contains(&needle)
                        || entry
                            .parent_title
                            .as_deref()
                            .is_some_and(|parent| parent.to_ascii_lowercase().contains(&needle))
                        || entry.watchlist_name.to_ascii_lowercase().contains(&needle))
            })
            .collect()
    }

    pub fn filter_completed_watchlists<'a>(
        &self,
        completed: &'a [CompletedWatchlistHighlight],
    ) -> Vec<&'a CompletedWatchlistHighlight> {
        let needle = self.query.trim().to_ascii_lowercase();
        completed
            .iter()
            .filter(|entry| {
                self.month.is_none_or(|month| entry.completed_month == month)
                    && (needle.is_empty() || entry.watchlist_name.to_ascii_lowercase().contains(&needle))
            })
            .collect()
    }
}

pub fn media_carries_screen_runtime(media_type: MediaType) -> bool {
    matches!(media_type, MediaType::Movie | MediaType::Episode | MediaType::Anime)
}

pub const fn media_display_label(media_type: MediaType) -> &'static str {
    match media_type {
        MediaType::Movie => "Movies",
        MediaType::Episode => "TV",
        MediaType::Comic => "Comics",
        MediaType::Book => "Books",
        MediaType::Game => "Games",
        MediaType::Anime => "Anime",
        MediaType::Manga => "Manga",
    }
}

pub fn pluralize(count: usize, singular: &str, plural: &str) -> String {
    format!("{} {}", format_count(count), if count == 1 { singular } else { plural })
}
