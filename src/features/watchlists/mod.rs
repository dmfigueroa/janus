use sea_orm::DatabaseConnection;

#[derive(Clone)]
pub struct Watchlists(pub DatabaseConnection);

pub use crate::database::entities::media_type::MediaType;
pub(crate) use cooldown::CooldownCutoff;
pub use field_patch::FieldPatch;
pub(crate) use format::poster_url;
pub use item_metadata::{
    EpisodeLabel, ItemAuthors, ItemFieldUpdates, ItemMetadataError, ItemTitle, ParentTitle,
    PosterPath, ReleaseDate, RuntimeMinutes, SeasonNumber, VoteAverage, WatchlistItemChanges,
    format_vote_average,
};
pub use item_order::ItemOrderMode;
pub use lifecycle::{
    CardAction, CardReceipt, LifecycleOutcome, RotateCard, RotateOutcome, RotatedCard, SkipOutcome,
    UndoOutcome,
};
pub(crate) use rank::{NEXT_MEDIA_TYPE, WatchlistRank, select_rotating_watchlists};
pub use remove::{ParentRemovalPreview, RemovalLabels, RemovalResult};
pub(crate) use snapshot::{ConditionalSnapshot, FocusSnapshot, all_summaries_in, hydrate};
pub use snapshot::{WatchlistDetail, WatchlistItem, WatchlistRecord, WatchlistSnapshot};
pub use summary::{
    SummarySelection, WatchlistLifecycle, WatchlistStats, WatchlistSummary, build_stats,
    compare_recency, progress, stats_from_items,
};
pub(crate) use summary_queries::{CountedWatchlist, summaries_by_ids};
pub(crate) use watched_patch::{
    PatchEdit, SurgicalWatchedSnapshot, WatchedPatchSnapshot, WatchedRunItems,
};
pub use write::{DeleteOutcome, SetWatched, SetWatchedOutcome};

mod cooldown;
mod custom_ranks;
mod field_patch;
mod item_order;
pub mod merge;
mod rank;
mod remove;
mod snapshot;
pub(crate) mod storage;
mod summary;
mod summary_queries;

pub mod addition;
pub mod movement;

pub mod delete_web;
pub mod lifecycle_http;
pub mod merge_web;
pub(crate) mod move_web;
pub mod remove_web;
pub mod web;

pub mod mcp;

pub mod discovery;

pub mod browse;

pub(crate) mod format;
mod surface;
pub(crate) use surface::WatchlistSurface;

pub mod dialog;

pub mod item_dialog;

pub mod reorder;

mod timeline;
mod timeline_load;
pub use timeline::{TimelineFilters, TimelineMode, TimelineView};

mod item_metadata;
mod lifecycle;
mod watched_patch;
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
