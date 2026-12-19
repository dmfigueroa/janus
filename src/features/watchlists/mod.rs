use sea_orm::DatabaseConnection;

#[derive(Clone)]
pub struct Watchlists(pub DatabaseConnection);

pub use crate::database::entities::media_type::MediaType;
pub(crate) use cooldown::CooldownCutoff;
pub use delete::DeleteOutcome;
pub use field_patch::FieldPatch;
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
pub(crate) use rank::{
    NEXT_MEDIA_TYPE, WatchlistRank, next_unwatched_media_type, select_rotating_watchlists,
};
pub use remove::{ParentRemovalPreview, RemovalLabels, RemovalResult};
pub(crate) use snapshot::{ConditionalSnapshot, FocusSnapshot, all_summaries_in, hydrate};
pub use snapshot::{WatchlistDetail, WatchlistItem, WatchlistRecord, WatchlistSnapshot};
pub use summary::{
    SummarySelection, WatchlistLifecycle, WatchlistStats, WatchlistSummary, build_stats,
    compare_recency, progress, stats_from_items,
};
pub(crate) use summary_ids::summaries_by_ids;
pub(crate) use watched_patch::{
    SurgicalWatchedSnapshot, TimelineEdit, WatchedPatchSnapshot, WatchedRunItems,
};
pub use write::{SetWatched, SetWatchedOutcome};

mod choices;
mod cooldown;
mod custom_ranks;
mod delete;
mod field_patch;
mod item_order;
pub mod merge;
mod rank;
mod remove;
mod snapshot;
pub(crate) mod storage;
mod summary;
mod summary_ids;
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
mod poster;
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
