//! Derived watchlist state shared by detail snapshots and summary reads.
//!
//! Progress, next unwatched item and poster selection have one implementation
//! here so callers never coordinate those rules themselves.

use super::MediaType;
use super::WatchlistItem;
use super::snapshot::WatchlistRecord;

/// Home grouping for a watchlist.
///
/// Empty wins, then completed, then paused. Everything else stays in rotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchlistLifecycle {
    Rotation,
    Completed,
    Empty,
    Paused,
}

/// Derived counts, progress, next unwatched item and cover metadata.
#[derive(Clone, Debug, PartialEq)]
pub struct WatchlistStats {
    pub total_items: usize,
    pub watched_items: usize,
    pub progress: u64,
    pub next_unwatched: Option<WatchlistItem>,
    pub cover_image: Option<String>,
    pub cover_media_type: Option<MediaType>,
}

/// A watchlist row plus its derived statistics.
#[derive(Clone, Debug, PartialEq)]
pub struct WatchlistSummary {
    pub watchlist: WatchlistRecord,
    pub stats: WatchlistStats,
}

impl WatchlistSummary {
    /// Whether this watchlist has no items.
    pub fn is_empty(&self) -> bool {
        self.stats.total_items == 0
    }

    /// Whether every item is watched and the list is non-empty.
    pub fn is_completed(&self) -> bool {
        self.stats.total_items > 0 && self.stats.watched_items == self.stats.total_items
    }

    /// Whether this watchlist is currently paused.
    pub fn is_paused(&self) -> bool {
        self.watchlist.is_paused()
    }

    /// Lifecycle section for home grouping.
    ///
    /// Empty wins over paused. Completed wins over paused. Otherwise paused or
    /// rotation.
    pub fn lifecycle(&self) -> WatchlistLifecycle {
        if self.is_empty() {
            WatchlistLifecycle::Empty
        } else if self.is_completed() {
            WatchlistLifecycle::Completed
        } else if self.is_paused() {
            WatchlistLifecycle::Paused
        } else {
            WatchlistLifecycle::Rotation
        }
    }

    pub fn eligible(&self) -> bool {
        self.lifecycle() == WatchlistLifecycle::Rotation
    }
}

/// The items selected for a summary, before their values are derived.
pub struct SummarySelection {
    next_unwatched: Option<WatchlistItem>,
    cover_image: Option<String>,
    cover_media_type: Option<MediaType>,
}

impl SummarySelection {
    pub fn new(next_unwatched: Option<WatchlistItem>, first_item: Option<&WatchlistItem>) -> Self {
        let cover = next_unwatched.as_ref().or(first_item);
        Self {
            cover_image: cover.and_then(|item| item.poster_path.clone()),
            cover_media_type: cover.map(|item| item.media_type),
            next_unwatched,
        }
    }
}

/// Builds summary state from stored counts and selected items.
pub fn build_stats(
    total_items: usize,
    watched_items: usize,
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

/// Derives summary state from an already loaded detail item snapshot.
pub fn stats_from_items(items: &[WatchlistItem]) -> WatchlistStats {
    let watched_items = items.iter().filter(|item| item.is_watched).count();
    let next_unwatched = items.iter().find(|item| item.is_unwatched()).cloned();
    build_stats(
        items.len(),
        watched_items,
        SummarySelection::new(next_unwatched, items.first()),
    )
}

pub fn progress(total_items: usize, watched_items: usize) -> u64 {
    if total_items == 0 {
        0
    } else if total_items == watched_items {
        100
    } else {
        let percentage = (watched_items as f64 / total_items as f64 * 100.0).round();
        // Completed lists report 100 above; partial lists stay below it.
        percentage.min(99.0) as u64
    }
}

/// Global rotation recency order matching v1 (`last_watched_at IS NULL` first,
/// then oldest `last_watched_at`, oldest `created_at`, lowest `id`).
pub fn compare_recency(left: &WatchlistSummary, right: &WatchlistSummary) -> std::cmp::Ordering {
    left.watchlist
        .last_watched_at
        .is_some()
        .cmp(&right.watchlist.last_watched_at.is_some())
        .then_with(|| {
            left.watchlist
                .last_watched_at
                .cmp(&right.watchlist.last_watched_at)
        })
        .then_with(|| left.watchlist.created_at.cmp(&right.watchlist.created_at))
        .then_with(|| left.watchlist.id.cmp(&right.watchlist.id))
}
