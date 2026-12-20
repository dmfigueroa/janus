use super::snapshot::WatchlistRecord;
use super::{MediaType, WatchlistItem};
use serde::Serialize;

/// Empty wins, then completed, then paused. Everything else stays in rotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchlistLifecycle {
    Rotation,
    Completed,
    Empty,
    Paused,
}

impl WatchlistLifecycle {
    pub(crate) const EMPTY: &'static str = "empty";
    pub(crate) const COMPLETED: &'static str = "completed";
    pub(crate) const PAUSED: &'static str = "paused";

    pub(crate) fn classify(total: i64, watched: i64, paused: bool) -> Self {
        if total == 0 {
            Self::Empty
        } else if watched == total {
            Self::Completed
        } else if paused {
            Self::Paused
        } else {
            Self::Rotation
        }
    }

    pub(crate) fn from_section_key(key: &str) -> Option<Self> {
        match key {
            Self::COMPLETED => Some(Self::Completed),
            Self::EMPTY => Some(Self::Empty),
            Self::PAUSED => Some(Self::Paused),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchlistStats {
    pub total_items: i64,
    pub watched_items: i64,
    pub progress: u64,
    pub next_unwatched: Option<WatchlistItem>,
    pub cover_image: Option<String>,
    pub cover_media_type: Option<MediaType>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchlistSummary {
    #[serde(flatten)]
    pub watchlist: WatchlistRecord,
    pub stats: WatchlistStats,
}

impl WatchlistSummary {
    pub fn is_empty(&self) -> bool {
        self.stats.total_items == 0
    }
    pub fn is_completed(&self) -> bool {
        self.stats.total_items > 0 && self.stats.watched_items == self.stats.total_items
    }
    pub fn is_paused(&self) -> bool {
        self.watchlist.is_paused()
    }
    pub fn lifecycle(&self) -> WatchlistLifecycle {
        WatchlistLifecycle::classify(
            self.stats.total_items,
            self.stats.watched_items,
            self.is_paused(),
        )
    }
    pub fn eligible(&self) -> bool {
        self.lifecycle() == WatchlistLifecycle::Rotation
    }
}

pub struct SummarySelection {
    next_unwatched: Option<WatchlistItem>,
    cover_image: Option<String>,
    cover_media_type: Option<MediaType>,
}

impl SummarySelection {
    pub(crate) fn from_selected_item(item: WatchlistItem) -> Self {
        Self {
            cover_image: item.poster_path.clone(),
            cover_media_type: Some(item.media_type),
            next_unwatched: item.is_unwatched().then_some(item),
        }
    }
    pub fn new(next_unwatched: Option<WatchlistItem>, first_item: Option<&WatchlistItem>) -> Self {
        let cover = next_unwatched.as_ref().or(first_item);
        Self {
            cover_image: cover.and_then(|item| item.poster_path.clone()),
            cover_media_type: cover.map(|item| item.media_type),
            next_unwatched,
        }
    }
}

pub fn build_stats(
    total_items: i64,
    watched_items: i64,
    selection: SummarySelection,
) -> WatchlistStats {
    WatchlistStats {
        total_items,
        watched_items,
        progress: progress(total_items, watched_items),
        next_unwatched: selection.next_unwatched,
        cover_image: selection.cover_image,
        cover_media_type: selection.cover_media_type,
    }
}

pub fn stats_from_items(items: &[WatchlistItem]) -> WatchlistStats {
    let watched = items.iter().filter(|item| item.is_watched).count() as i64;
    let next_unwatched = items.iter().find(|item| item.is_unwatched()).cloned();
    build_stats(
        items.len() as i64,
        watched,
        SummarySelection::new(next_unwatched, items.first()),
    )
}

pub fn progress(total_items: i64, watched_items: i64) -> u64 {
    if total_items == 0 {
        0
    } else if total_items == watched_items {
        100
    } else {
        // Completed lists report 100 above; partial lists stay below it.
        ((watched_items as f64 / total_items as f64 * 100.0).round()).min(99.0) as u64
    }
}

pub fn compare_recency(left: &WatchlistSummary, right: &WatchlistSummary) -> std::cmp::Ordering {
    left.watchlist.compare_recency(&right.watchlist)
}
