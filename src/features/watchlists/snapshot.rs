use super::storage::{self, ItemCounts};
use super::summary::{self, WatchlistSummary};
pub(crate) use super::summary::{all_summaries_in, hydrate, hydrate_with_counts};
use super::timeline::TimelineFilters;
use super::window::{self, TimelineWindow};
use super::{ItemOrderMode, Watchlists};
pub use crate::database::entities::{watchlist_items::Model as WatchlistItem, watchlists::Model as WatchlistRecord};
use axum::http::HeaderValue;
use sea_orm::{DbErr, TransactionTrait};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;

impl WatchlistRecord {
    pub(crate) fn compare_recency(&self, other: &Self) -> std::cmp::Ordering {
        self.last_watched_at
            .cmp(&other.last_watched_at)
            .then_with(|| self.created_at.cmp(&other.created_at))
            .then_with(|| self.id.cmp(&other.id))
    }

    pub fn is_paused(&self) -> bool {
        self.paused_at.is_some()
    }
}

impl WatchlistItem {
    pub fn is_unwatched(&self) -> bool {
        !self.is_watched
    }

    pub fn matches_text(&self, lowercase_query: &str) -> bool {
        [self.title.as_str()]
            .into_iter()
            .chain(self.parent_title.as_deref())
            .chain(self.episode.as_deref())
            .any(|value| value.to_ascii_lowercase().contains(lowercase_query))
    }

    pub fn group_title(&self) -> (&str, &str) {
        (self.parent_id.as_deref().unwrap_or(&self.tmdb_id), self.parent_title.as_deref().unwrap_or(&self.title))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WatchlistSnapshot {
    pub watchlist: WatchlistSummary,
    pub items: Vec<WatchlistItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WatchlistDetail {
    pub watchlist: WatchlistSummary,
    pub items: Vec<WatchlistItem>,
    pub order_token: String,
}

pub(crate) enum ConditionalWindow {
    NotModified { etag: String },
    Window { window: Box<TimelineWindow>, etag: String },
}

pub(crate) struct FocusSnapshot {
    pub watchlist_id: i64,
    pub custom_order: bool,
    pub requested: Option<WatchlistItem>,
    pub previous: Option<WatchlistItem>,
    pub default_focused: Option<WatchlistItem>,
}

pub(crate) struct WatchedRunSlice {
    pub watchlist: WatchlistRecord,
    pub items: Vec<WatchlistItem>,
    pub prev_year: Option<String>,
    pub next_year: Option<String>,
}

impl Watchlists {
    pub async fn snapshot(&self, id: i64) -> Result<Option<WatchlistSnapshot>, DbErr> {
        let transaction = self.0.begin().await?;
        let Some(watchlist) = storage::watchlist(&transaction, id).await? else {
            return Ok(None);
        };
        let items = storage::items(&transaction, id, watchlist.item_order_mode, None).await?;
        transaction.commit().await?;
        let stats = summary::stats_from_items(&items);
        Ok(Some(WatchlistSnapshot { watchlist: WatchlistSummary { watchlist, stats }, items }))
    }

    pub async fn detail(&self, id: i64) -> Result<Option<WatchlistDetail>, DbErr> {
        let Some(snapshot) = self.snapshot(id).await? else {
            return Ok(None);
        };
        let order_token = order_token(id, snapshot.watchlist.watchlist.item_order_mode, &snapshot.items);
        Ok(Some(WatchlistDetail { watchlist: snapshot.watchlist, items: snapshot.items, order_token }))
    }

    pub async fn summary(&self, id: i64) -> Result<Option<WatchlistSummary>, DbErr> {
        let transaction = self.0.begin().await?;
        let Some(header) = storage::watchlist(&transaction, id).await? else {
            return Ok(None);
        };
        let summaries = hydrate(&transaction, vec![header], &[id]).await?;
        transaction.commit().await?;
        Ok(summaries.into_iter().next())
    }

    pub(crate) async fn detail_window_if_modified(
        &self,
        id: i64,
        if_none_match: Option<&HeaderValue>,
        filters: &TimelineFilters,
        expanded_ids: &[i64],
        etag_for: impl FnOnce(&WatchlistRecord, ItemCounts, i64) -> String,
    ) -> Result<Option<ConditionalWindow>, DbErr> {
        let transaction = self.0.begin().await?;
        let Some(watchlist) = storage::watchlist(&transaction, id).await? else {
            return Ok(None);
        };
        let counts = storage::counts_for(&transaction, &[id]).await?.remove(&id).unwrap_or_default();
        let revision = storage::revision(&transaction, id).await?;
        let etag = etag_for(&watchlist, counts, revision);
        if crate::http::if_none_match_matches(if_none_match, &etag) {
            transaction.commit().await?;
            return Ok(Some(ConditionalWindow::NotModified { etag }));
        }
        let normalized_query = filters.normalized_query();
        let window = window::load_window_in(
            &transaction,
            watchlist,
            counts,
            &normalized_query,
            filters.unwatched,
            filters.focus,
            expanded_ids,
            None,
        )
        .await?;
        transaction.commit().await?;
        Ok(Some(ConditionalWindow::Window { window: Box::new(window), etag }))
    }

    pub(crate) async fn load_timeline_window(
        &self,
        id: i64,
        filters: &TimelineFilters,
        expanded_ids: &[i64],
        after_id: Option<i64>,
    ) -> Result<Option<TimelineWindow>, DbErr> {
        let transaction = self.0.begin().await?;
        let Some(watchlist) = storage::watchlist(&transaction, id).await? else {
            return Ok(None);
        };
        let counts = if after_id.is_some() {
            ItemCounts::default()
        } else {
            storage::counts_for(&transaction, &[id]).await?.remove(&id).unwrap_or_default()
        };
        let normalized_query = filters.normalized_query();
        let window = window::load_window_in(
            &transaction,
            watchlist,
            counts,
            &normalized_query,
            filters.unwatched,
            filters.focus,
            expanded_ids,
            after_id,
        )
        .await?;
        transaction.commit().await?;
        Ok(Some(window))
    }

    pub(crate) async fn focus_snapshot(
        &self,

        watchlist_id: i64,

        item_id: i64,

        previous_focus: Option<i64>,

        normalized_query: &str,

        unwatched_only: bool,
    ) -> Result<Option<FocusSnapshot>, DbErr> {
        let transaction = self.0.begin().await?;
        let Some(mode) = storage::item_order_mode(&transaction, watchlist_id).await? else {
            return Ok(None);
        };
        let ids: Vec<i64> = std::iter::once(item_id).chain(previous_focus.filter(|&prev| prev != item_id)).collect();
        let fetched = storage::items_by_ids(&transaction, watchlist_id, &ids).await?;
        let find_matching =
            |target: i64| fetched.iter().find(|item| item.id == target && item.matches_text(normalized_query)).cloned();
        let requested = find_matching(item_id);
        let previous = previous_focus.and_then(find_matching);
        let needs_default = previous_focus.is_none()
            || requested.is_none()
            || requested.as_ref().is_some_and(WatchlistItem::is_unwatched);
        let default_focused = if needs_default {
            storage::default_focused_item(&transaction, watchlist_id, mode, normalized_query, unwatched_only).await?
        } else {
            None
        };
        transaction.commit().await?;
        Ok(Some(FocusSnapshot {
            watchlist_id,
            custom_order: mode == ItemOrderMode::Custom,
            requested,
            previous,
            default_focused,
        }))
    }

    pub(crate) async fn watched_run_slice(
        &self,

        watchlist_id: i64,

        query: &str,

        start_item_id: i64,
    ) -> Result<Option<WatchedRunSlice>, DbErr> {
        let transaction = self.0.begin().await?;
        let Some(watchlist) = storage::watchlist(&transaction, watchlist_id).await? else {
            return Ok(None);
        };
        let (items, prev_year, next_year) = window::load_watched_run_in(
            &transaction,
            watchlist_id,
            watchlist.item_order_mode,
            &query.trim().to_ascii_lowercase(),
            start_item_id,
        )
        .await?;
        transaction.commit().await?;
        Ok(Some(WatchedRunSlice { watchlist, items, prev_year, next_year }))
    }

    pub(crate) async fn card_menu_state(&self, id: i64) -> Result<Option<(bool, bool)>, DbErr> {
        let transaction = self.0.begin().await?;
        let Some(header) = storage::watchlist(&transaction, id).await? else {
            return Ok(None);
        };
        let paused = header.is_paused();
        let can_skip = !paused && storage::has_unwatched_item(&transaction, id).await?;
        transaction.commit().await?;
        Ok(Some((paused, can_skip)))
    }

    pub async fn record(&self, id: i64) -> Result<Option<WatchlistRecord>, DbErr> {
        storage::watchlist(&self.0, id).await
    }

    pub async fn item(&self, watchlist_id: i64, item_id: i64) -> Result<Option<WatchlistItem>, DbErr> {
        storage::item_in_watchlist(&self.0, watchlist_id, item_id).await
    }

    pub async fn all_summaries(&self) -> Result<Vec<WatchlistSummary>, DbErr> {
        let (summaries, ()) =
            self.summaries_for(|headers| (headers.iter().map(|header| header.id).collect(), ())).await?;
        Ok(summaries)
    }

    pub(super) async fn summaries_for<T, F>(&self, select: F) -> Result<(Vec<WatchlistSummary>, T), DbErr>
    where
        F: FnOnce(&[WatchlistRecord]) -> (Vec<i64>, T),
    {
        let transaction = self.0.begin().await?;
        let headers = storage::all_watchlists(&transaction).await?;
        let (ids, selected) = select(&headers);
        let summaries = hydrate(&transaction, headers, &ids).await?;
        transaction.commit().await?;
        Ok((summaries, selected))
    }
}

pub(crate) fn order_token(id: i64, mode: ItemOrderMode, items: &[WatchlistItem]) -> String {
    order_token_from_ids(id, mode, items.iter().map(|item| item.id))
}

pub(crate) fn order_token_from_ids(id: i64, mode: ItemOrderMode, ids: impl IntoIterator<Item = i64>) -> String {
    let mut hasher = Sha256::new();
    let mut buffer = String::with_capacity(32);
    let _ = write!(buffer, "{id}:{}:", mode.as_str());
    hasher.update(buffer.as_bytes());
    for (index, item_id) in ids.into_iter().enumerate() {
        buffer.clear();
        if index > 0 {
            buffer.push(',');
        }
        let _ = write!(buffer, "{item_id}");
        hasher.update(buffer.as_bytes());
    }
    format!("sha256:{:x}", hasher.finalize())
}
