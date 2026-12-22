use sea_orm::DatabaseConnection;
use serde::{Deserialize, Deserializer};

#[derive(Clone)]
pub struct Watchlists(pub DatabaseConnection);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FieldPatch<T> {
    #[default]
    Keep,
    Clear,
    Replace(T),
}

impl<T> FieldPatch<T> {
    pub fn map<U>(self, map: impl FnOnce(T) -> U) -> FieldPatch<U> {
        match self {
            Self::Keep => FieldPatch::Keep,
            Self::Clear => FieldPatch::Clear,
            Self::Replace(value) => FieldPatch::Replace(map(value)),
        }
    }

    pub fn try_map<U, E>(self, parse: impl FnOnce(T) -> Result<U, E>) -> Result<FieldPatch<U>, E> {
        match self {
            Self::Keep => Ok(FieldPatch::Keep),
            Self::Clear => Ok(FieldPatch::Clear),
            Self::Replace(value) => parse(value).map(FieldPatch::Replace),
        }
    }

    pub(super) fn into_sql_value<V>(self, map: impl FnOnce(T) -> Option<V>) -> Option<sea_orm::Value>
    where
        Option<V>: Into<sea_orm::Value>,
    {
        match self {
            Self::Keep => None,
            Self::Clear => Some(Option::<V>::None.into()),
            Self::Replace(value) => Some(map(value).into()),
        }
    }

    pub fn as_ref(&self) -> FieldPatch<&T> {
        match self {
            Self::Keep => FieldPatch::Keep,
            Self::Clear => FieldPatch::Clear,
            Self::Replace(value) => FieldPatch::Replace(value),
        }
    }

    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Replace(value) => Some(value),
            Self::Keep | Self::Clear => None,
        }
    }

    pub fn is_keep(&self) -> bool {
        matches!(self, Self::Keep)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for FieldPatch<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Option::<T>::deserialize(deserializer).map(|value| value.map_or(Self::Clear, Self::Replace))
    }
}

pub(crate) mod format {
    use chrono::{DateTime, Datelike, NaiveDate, Utc};

    pub(crate) const MAX_WATCHLIST_NAME_CHARS: usize = 120;
    pub(crate) const MAX_WATCHLIST_DESCRIPTION_CHARS: usize = 2000;
    pub(crate) const MAX_ITEM_TITLE_CHARS: usize = 250;
    pub(crate) const MAX_LINEUP_NAME_CHARS: usize = 120;
    const MONTHS: [&str; 12] = [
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

    pub(crate) fn poster_url(path: &str, image_base: &str) -> String {
        if path.is_empty() {
            String::new()
        } else if path.starts_with("https://") || path.starts_with("http://") {
            path.into()
        } else {
            format!("{image_base}{}", path.trim_start_matches('/'))
        }
    }

    pub(crate) fn format_count(value: impl std::fmt::Display) -> String {
        let digits = value.to_string();
        let len = digits.len();
        if len <= 3 {
            return digits;
        }
        let mut out = String::with_capacity(len + (len - 1) / 3);
        for (index, ch) in digits.chars().enumerate() {
            if index > 0 && (len - index).is_multiple_of(3) {
                out.push(',');
            }
            out.push(ch);
        }
        out
    }

    pub(crate) fn format_runtime(minutes: Option<i64>) -> String {
        let Some(minutes) = minutes.filter(|&minutes| minutes > 0) else {
            return String::new();
        };
        match (minutes / 60, minutes % 60) {
            (hours, rem) if hours > 0 && rem > 0 => format!("{}h {rem}m", format_count(hours)),
            (hours, _) if hours > 0 => format!("{}h", format_count(hours)),
            (_, rem) => format!("{rem}m"),
        }
    }

    pub(crate) fn format_authors(authors: &[String]) -> (String, String) {
        if authors.is_empty() {
            return (String::new(), String::new());
        }
        let full = authors.join(", ");
        if authors.len() <= 3 {
            return (full.clone(), full);
        }
        (format!("{} +{} more", authors[..3].join(", "), authors.len() - 3), full)
    }

    pub(crate) fn display_year_str(date: &str) -> &str {
        if date.is_empty() { "TBA" } else { date.split_once('-').map_or(date, |(year, _)| year) }
    }

    pub(crate) fn display_year(date: &str) -> String {
        display_year_str(date).into()
    }

    pub(crate) fn format_release_date(date: &str, include_year: bool) -> String {
        if date.is_empty() {
            return String::new();
        }
        let parts: Vec<&str> = date.split('-').collect();
        let month_name = |year: &str, month: &str| {
            (year.len() == 4 && month.len() == 2)
                .then(|| month.parse::<usize>().ok()?.checked_sub(1).and_then(|i| MONTHS.get(i).copied()))
                .flatten()
        };
        match parts.as_slice() {
            [year, month, day] if day.len() == 2 => month_name(year, month)
                .map(|name| {
                    let day = day.trim_start_matches('0');
                    if include_year { format!("{name} {day}, {year}") } else { format!("{name} {day}") }
                })
                .unwrap_or_default(),
            [year, month] => month_name(year, month)
                .map(|name| if include_year { format!("{name} {year}") } else { name.into() })
                .unwrap_or_default(),
            [year] if year.len() == 4 && year.bytes().all(|byte| byte.is_ascii_digit()) => (*year).into(),
            _ => String::new(),
        }
    }

    pub(crate) fn format_timestamp_date(value: &str) -> Option<String> {
        let trimmed = value.trim();
        let date =
            DateTime::parse_from_rfc3339(trimmed).map(|parsed| parsed.with_timezone(&Utc).date_naive()).ok().or_else(
                || NaiveDate::parse_from_str(trimmed.split(['T', ' ']).next().unwrap_or(trimmed), "%Y-%m-%d").ok(),
            )?;
        (date.year() > 1970)
            .then(|| MONTHS.get(date.month0() as usize).map(|name| format!("{name} {}, {}", date.day(), date.year())))
            .flatten()
    }

    pub(crate) fn format_paused_date(value: &str) -> Option<String> {
        format_timestamp_date(value)
    }
}

pub use crate::database::entities::media_type::MediaType;
pub(crate) use browse::WatchlistSurface;
pub(crate) use format::poster_url;
pub use item_metadata::{
    EpisodeLabel, ItemAuthors, ItemFieldUpdates, ItemMetadataError, ItemTitle, ParentTitle, PosterPath, ReleaseDate,
    RuntimeMinutes, SeasonNumber, VoteAverage, WatchlistItemChanges, format_vote_average,
};
pub use item_order::ItemOrderMode;
pub(crate) use item_order::{NEXT_MEDIA_TYPE, WatchlistRank, select_rotating_watchlists};
pub(crate) use lifecycle::CooldownCutoff;
pub use lifecycle::{
    CardAction, CardReceipt, LifecycleOutcome, RotateCard, RotateOutcome, RotatedCard, SkipOutcome, UndoOutcome,
};
pub(crate) use snapshot::{ConditionalWindow, FocusSnapshot, all_summaries_in, hydrate};
pub use snapshot::{WatchlistDetail, WatchlistItem, WatchlistRecord, WatchlistSnapshot};
pub(crate) use summary::{CountedWatchlist, contains_case_insensitive, summaries_by_ids, sync_dirty_stats};
pub use summary::{
    SummarySelection, WatchlistLifecycle, WatchlistStats, WatchlistSummary, build_stats, compare_recency, progress,
    stats_from_items,
};
pub use timeline::{TimelineFilters, TimelineMode, TimelineView};
pub(crate) use watched_patch::{PatchEdit, SurgicalWatchedSnapshot, WatchedPatchSnapshot, WatchedRunItems};
pub use write::{DeleteOutcome, ParentRemovalPreview, RemovalLabels, RemovalResult, SetWatched, SetWatchedOutcome};

pub mod addition;
pub mod browse;
pub mod dialog;
pub mod discovery;
pub mod item_dialog;
mod item_metadata;

pub(crate) use reorder::item_order;

pub(crate) mod item_web;
mod lifecycle;
pub mod lifecycle_http;
pub mod mcp;
pub mod merge;
pub mod merge_web;
pub mod movement;
pub mod reorder;
mod snapshot;
pub(crate) mod storage;
mod summary;
mod timeline;
mod watched_patch;
pub mod web;
mod window;
mod write;

#[cfg(test)]
pub(crate) fn test_record(id: i64, name: impl Into<String>) -> WatchlistRecord {
    WatchlistRecord {
        id,
        name: name.into(),
        description: None,
        created_at: "2024-01-01 00:00:00".into(),
        updated_at: None,
        last_watched_at: None,
        rotation_entry_position: None,
        last_item_added_at: None,
        item_order_mode: ItemOrderMode::Release,
        paused_at: None,
    }
}

#[cfg(test)]
pub(crate) fn test_item(id: i64, is_watched: bool, release_date: Option<String>) -> WatchlistItem {
    WatchlistItem {
        id,
        watchlist_id: 1,
        tmdb_id: format!("id-{id}"),
        source: "tmdb".into(),
        media_type: MediaType::Movie,
        title: format!("Item {id}"),
        parent_id: None,
        parent_title: None,
        season: None,
        episode: None,
        poster_path: None,
        release_date,
        vote_average: None,
        runtime: None,
        custom_rank: Some(id),
        is_watched,
        authors: None,
        added_at: "2024-01-01 00:00:00".into(),
    }
}
