use sea_orm::DatabaseConnection;

#[derive(Clone)]
pub struct Watchlists(pub DatabaseConnection);

pub use delete::DeleteOutcome;
pub use item_order::ItemOrderMode;
pub use media_type::MediaType;
pub use remove::{ParentRemovalPreview, RemovalLabels, RemovalResult};
pub(crate) use snapshot::all_summaries_in;
pub use snapshot::{WatchlistDetail, WatchlistItem, WatchlistRecord};
pub use summary::{
    SummarySelection, WatchlistLifecycle, WatchlistStats, WatchlistSummary, build_stats,
    compare_recency, progress, stats_from_items,
};
pub use write::{
    CardAction, CardReceipt, FieldPatch, ItemMetadataError, ItemTitle, LifecycleOutcome,
    PosterPath, ReleaseDate, RotateCard, RotateOutcome, SetWatched, SetWatchedOutcome, SkipOutcome,
    UndoCard, UndoOutcome, WatchlistItemChanges,
};

mod delete;
mod item_order;
mod media_type;
pub mod merge;
mod remove;
mod snapshot;
mod storage;
mod summary;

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

mod poster;

pub mod dialog;

pub mod item_dialog;

pub mod reorder;

mod timeline;
pub use timeline::{TimelineFilters, TimelineView};

mod write;
