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
pub(crate) use snapshot::{ConditionalSnapshot, FocusSnapshot, all_summaries_in, hydrate};
pub use snapshot::{WatchlistDetail, WatchlistItem, WatchlistRecord, WatchlistSnapshot};
pub(crate) use summary::{CountedWatchlist, summaries_by_ids};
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
pub(crate) mod format;
pub mod item_dialog;
mod item_metadata;
mod item_order;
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
