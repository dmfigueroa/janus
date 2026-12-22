//! Pure-Rust domain types for the year-in-review read model.

use crate::database::entities::media_type::MediaType;
use crate::features::watchlists::format::{format_count, poster_url};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

pub const POSTER_WALL_PAGE_SIZE: usize = 48;

const POSTER_BASE: &str = "https://image.tmdb.org/t/p/w200/";
pub(crate) const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WrappedOrigin {
    Live,
    Frozen { frozen_at: String },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediumStat {
    pub media_type: MediaType,
    pub units: usize,
    pub distinct_parents: Option<usize>,
    pub runtime_minutes: Option<i64>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EraHighlight {
    pub dominant_decade: String,
    pub dated_items: usize,
    pub buckets: Vec<(String, usize)>,
    pub oldest: (String, i32),
    pub newest: (String, i32),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletedWatchlist {
    pub watchlist_id: i64,
    pub watchlist_name: String,
    pub total_items: Option<i64>,
    pub completed_on: String,
    pub completed_month: u8,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletedShow {
    pub parent_title: String,
    pub media_type: MediaType,
    pub episodes_watched: usize,
    pub completed_on: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CycleTimeHighlight {
    pub item: ConsumedEntry,
    pub added_on: String,
    pub cycle_days: i64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RotationHighlights {
    pub total_skips: usize,
    pub most_skipped: Option<(String, usize)>,
    pub total_pauses: usize,
    pub total_resumes: usize,
    pub most_paused: Option<(String, usize)>,
    pub longest_pause: Option<(String, i64)>,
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsumedEntry {
    pub canonical_work_key: String,
    pub media_type: MediaType,
    pub title: String,
    pub parent_title: Option<String>,
    pub sequence_label: String,
    pub watchlist_id: i64,
    pub watchlist_name: String,
    pub poster_path: Option<String>,
    pub release_year: Option<i32>,
    pub runtime_minutes: Option<i64>,
    pub occurred_at: String,
    pub occurred_date_label: String,
    pub occurred_month: u8,
    pub cycle_days: Option<i64>,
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WrappedReport {
    pub year: i32,
    pub timezone_offset_seconds: i32,
    pub origin: WrappedOrigin,
    pub total_items: usize,
    pub screen_runtime_minutes: i64,
    pub mediums: Vec<MediumStat>,
    pub monthly_counts: [usize; 12],
    pub eras: Option<EraHighlight>,
    pub completed_watchlists: Vec<CompletedWatchlist>,
    pub completed_shows: Vec<CompletedShow>,
    pub flow: FlowMetrics,
    pub deck_cards: Vec<HighlightDeckCard>,
    pub items: Vec<ConsumedEntry>,
}

impl WrappedOrigin {
    pub fn is_frozen(&self) -> bool {
        matches!(self, Self::Frozen { .. })
    }
}
impl HighlightDeckCard {
    pub const fn meta(self) -> (&'static str, &'static str) {
        match self {
            Self::YearOverview => ("var(--accent)", "Overview"),
            Self::MediumsAndRuntime => ("#6366f1", "Mediums"),
            Self::MonthlyCadence => ("#0ea5e9", "Monthly"),
            Self::ErasByReleaseDate => ("#f59e0b", "Eras"),
            Self::CompletedMilestones => ("var(--green)", "Finished"),
            Self::QueueFlow => ("#14b8a6", "Backlog"),
            Self::LongestCycleTime => ("#a855f7", "Longest wait"),
            Self::RotationPulse => ("#f97316", "Rotation"),
        }
    }
}
impl MediumStat {
    pub fn grain(&self, joiner: &str) -> String {
        let (s, p, parents) = match self.media_type {
            MediaType::Movie => ("movie", "movies", None),
            MediaType::Episode => ("episode", "episodes", Some(("show", "shows"))),
            MediaType::Comic => ("issue", "issues", Some(("volume", "volumes"))),
            MediaType::Book => ("book", "books", None),
            MediaType::Game => ("game", "games", None),
            MediaType::Anime => ("episode", "episodes", Some(("series", "series"))),
            MediaType::Manga => ("chapter", "chapters", Some(("series", "series"))),
        };
        let base = format!("{} {}", format_count(self.units), if self.units == 1 { s } else { p });
        match (self.distinct_parents, parents) {
            (Some(n), Some((ps, pp))) => format!("{base}{joiner}{} {}", format_count(n), if n == 1 { ps } else { pp }),
            _ => base,
        }
    }
}
impl FlowMetrics {
    pub fn delta_display(&self) -> (String, &'static str, &'static str) {
        match self.net_backlog_delta.cmp(&0) {
            Ordering::Less => (
                format!("-{}", format_count(self.net_backlog_delta.unsigned_abs())),
                "Backlog shrank",
                "wrapped-delta--shrunk",
            ),
            Ordering::Greater => (format!("+{}", format_count(self.net_backlog_delta)), "Backlog grew", "ui-accent"),
            Ordering::Equal => ("0".into(), "Queue held steady", ""),
        }
    }
}
impl ConsumedEntry {
    pub fn poster_url(&self) -> String {
        self.poster_path.as_deref().map_or_else(String::new, |p| poster_url(p, POSTER_BASE))
    }
    pub fn cycle_label(&self) -> String {
        self.cycle_days.filter(|&d| d >= 1).map_or_else(String::new, |d| format!("Waited {}d", format_count(d)))
    }
}
impl WrappedReport {
    pub fn peak_month(&self) -> Option<(&'static str, usize)> {
        let max = self.monthly_counts.iter().copied().max().filter(|&m| m > 0)?;
        Some((MONTHS[self.monthly_counts.iter().position(|&c| c == max)?], max))
    }
    pub fn month_bars(&self) -> Vec<(u8, &'static str, &'static str, usize, u8, bool)> {
        let max = self.monthly_counts.iter().copied().max().unwrap_or(0);
        let peak = (max > 0).then(|| self.monthly_counts.iter().position(|&c| c == max)).flatten();
        self.monthly_counts
            .iter()
            .enumerate()
            .map(|(i, &c)| ((i + 1) as u8, &MONTHS[i][..3], MONTHS[i], c, pct(c, max), peak == Some(i)))
            .collect()
    }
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
        let q = self.query.trim().to_ascii_lowercase();
        items
            .iter()
            .filter(|e| {
                self.medium.is_none_or(|m| e.media_type == m)
                    && self.month.is_none_or(|m| e.occurred_month == m)
                    && (q.is_empty()
                        || e.title.to_ascii_lowercase().contains(&q)
                        || e.parent_title.as_deref().is_some_and(|p| p.to_ascii_lowercase().contains(&q))
                        || e.watchlist_name.to_ascii_lowercase().contains(&q))
            })
            .collect()
    }
    pub fn filter_completed_watchlists<'a>(&self, list: &'a [CompletedWatchlist]) -> Vec<&'a CompletedWatchlist> {
        let q = self.query.trim().to_ascii_lowercase();
        list.iter()
            .filter(|e| {
                self.month.is_none_or(|m| e.completed_month == m)
                    && (q.is_empty() || e.watchlist_name.to_ascii_lowercase().contains(&q))
            })
            .collect()
    }
    pub fn filter_items_indexed<'a>(&self, items: &'a [ConsumedEntry], index: &[String]) -> Vec<&'a ConsumedEntry> {
        let query = self.query.trim().to_ascii_lowercase();
        items
            .iter()
            .enumerate()
            .filter(|(idx, entry)| {
                self.medium.is_none_or(|media| entry.media_type == media)
                    && self.month.is_none_or(|month| entry.occurred_month == month)
                    && (query.is_empty() || index.get(*idx).is_some_and(|haystack| haystack.contains(&query)))
            })
            .map(|(_, entry)| entry)
            .collect()
    }
    pub fn filter_completed_watchlists_indexed<'a>(
        &self,
        list: &'a [CompletedWatchlist],
        index: &[String],
    ) -> Vec<&'a CompletedWatchlist> {
        let query = self.query.trim().to_ascii_lowercase();
        list.iter()
            .enumerate()
            .filter(|(idx, entry)| {
                self.month.is_none_or(|month| entry.completed_month == month)
                    && (query.is_empty() || index.get(*idx).is_some_and(|haystack| haystack.contains(&query)))
            })
            .map(|(_, entry)| entry)
            .collect()
    }
    pub fn filter_completed_shows_indexed<'a>(
        &self,
        list: &'a [CompletedShow],
        index: &[String],
    ) -> Vec<&'a CompletedShow> {
        if self.medium.is_some_and(|media| !media_has_parents(media)) {
            return Vec::new();
        }
        let query = self.query.trim().to_ascii_lowercase();
        list.iter()
            .enumerate()
            .filter(|(idx, show)| {
                self.medium.is_none_or(|media| show.media_type == media)
                    && (query.is_empty() || index.get(*idx).is_some_and(|haystack| haystack.contains(&query)))
            })
            .map(|(_, show)| show)
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WallPagination {
    pub page: usize,
    pub page_size: usize,
    pub total_items: usize,
    pub total_pages: usize,
    pub has_more: bool,
    pub next_page: Option<usize>,
}

impl WallPagination {
    pub fn paginate<T>(items: &[T], requested_page: usize, page_size: usize) -> (&[T], Self) {
        let page_size = page_size.max(1);
        let total_items = items.len();
        let total_pages = total_items.div_ceil(page_size).max(1);
        let page = requested_page.clamp(1, total_pages);
        let start = (page - 1) * page_size;
        let end = (start + page_size).min(total_items);
        let next_page = (end < total_items).then_some(page + 1);
        (
            &items[start..end],
            Self { page, page_size, total_items, total_pages, has_more: next_page.is_some(), next_page },
        )
    }

    pub fn remaining(&self) -> usize {
        self.total_items.saturating_sub(self.page * self.page_size)
    }

    pub fn previous_page(&self) -> Option<usize> {
        (self.page > 1).then_some(self.page - 1)
    }
}

pub fn pct(part: usize, whole: usize) -> u8 {
    if whole == 0 { 0 } else { ((part as f64 / whole as f64) * 100.0).round() as u8 }
}
pub fn media_carries_screen_runtime(m: MediaType) -> bool {
    matches!(m, MediaType::Movie | MediaType::Episode | MediaType::Anime)
}
pub fn media_has_parents(m: MediaType) -> bool {
    matches!(m, MediaType::Episode | MediaType::Comic | MediaType::Anime | MediaType::Manga)
}
pub const fn media_display_label(m: MediaType) -> &'static str {
    match m {
        MediaType::Movie => "Movies",
        MediaType::Episode => "TV",
        MediaType::Comic => "Comics",
        MediaType::Book => "Books",
        MediaType::Game => "Games",
        MediaType::Anime => "Anime",
        MediaType::Manga => "Manga",
    }
}
