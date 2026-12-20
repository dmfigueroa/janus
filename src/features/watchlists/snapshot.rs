use axum::http::HeaderValue;
use sea_orm::{DbErr, TransactionTrait};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
};

use super::format::display_year_str;
use super::storage::{self, ItemCounts, ItemStub};
use super::summary::{self, SummarySelection, WatchlistSummary};
pub(crate) use super::summary::{all_summaries_in, hydrate, hydrate_with_counts};
use super::timeline::{TimelineFilters, slice_window};
use super::{ItemOrderMode, MediaType, Watchlists};

pub use crate::database::entities::{watchlist_items::Model as WatchlistItem, watchlists::Model as WatchlistRecord};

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
pub(crate) enum ConditionalSnapshot {
    NotModified { etag: String },
    Snapshot { snapshot: Box<WatchlistSnapshot>, etag: String },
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
pub(crate) struct TimelineChunkSlice {
    pub watchlist: WatchlistRecord,
    pub items: Vec<WatchlistItem>,
    pub default_focused: Option<WatchlistItem>,
    pub focus_exists: bool,
    pub continues_year: bool,
    pub next_after: Option<i64>,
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
    pub(crate) async fn initial_snapshot(
        &self,
        id: i64,
        initial_rows: u64,
    ) -> Result<Option<WatchlistSnapshot>, DbErr> {
        let transaction = self.0.begin().await?;
        let Some(watchlist) = storage::watchlist(&transaction, id).await? else {
            return Ok(None);
        };
        let counts = storage::counts_for(&transaction, &[id]).await?.remove(&id).unwrap_or_default();
        let items = storage::items(
            &transaction,
            id,
            watchlist.item_order_mode,
            Some(initial_rows + counts.watched_items as u64 + 1),
        )
        .await?;
        transaction.commit().await?;
        Ok(Some(snapshot_from_limited_items(watchlist, counts, items)))
    }
    pub(crate) async fn detail_if_modified(
        &self,
        id: i64,
        if_none_match: Option<&HeaderValue>,
        initial_rows: Option<u64>,
        etag_for: impl FnOnce(&WatchlistRecord, ItemCounts, i64) -> String,
    ) -> Result<Option<ConditionalSnapshot>, DbErr> {
        let transaction = self.0.begin().await?;
        let Some(watchlist) = storage::watchlist(&transaction, id).await? else {
            return Ok(None);
        };
        let counts = storage::counts_for(&transaction, &[id]).await?.remove(&id).unwrap_or_default();
        let revision = storage::revision(&transaction, id).await?;
        let etag = etag_for(&watchlist, counts, revision);
        if crate::http::if_none_match_matches(if_none_match, &etag) {
            transaction.commit().await?;
            return Ok(Some(ConditionalSnapshot::NotModified { etag }));
        }
        let read_limit = initial_rows.map(|rows| rows + counts.watched_items as u64 + 1);
        let items = storage::items(&transaction, id, watchlist.item_order_mode, read_limit).await?;
        transaction.commit().await?;
        Ok(Some(ConditionalSnapshot::Snapshot {
            snapshot: Box::new(snapshot_from_limited_items(watchlist, counts, items)),
            etag,
        }))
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
        let stubs = storage::item_stubs(
            &transaction,
            watchlist_id,
            watchlist.item_order_mode,
            &query.trim().to_ascii_lowercase(),
        )
        .await?;
        let Some((start, end)) = watched_run_bounds(&stubs, start_item_id) else {
            transaction.commit().await?;
            return Ok(Some(WatchedRunSlice { watchlist, items: Vec::new(), prev_year: None, next_year: None }));
        };
        let run_ids: Vec<i64> = stubs[start..end].iter().map(|stub| stub.id).collect();
        let prev_year = start.checked_sub(1).map(|index| stub_year(&stubs[index]).to_owned());
        let next_year = stubs.get(end).map(|stub| stub_year(stub).to_owned());
        let fetched = storage::items_by_ids(&transaction, watchlist_id, &run_ids).await?;
        transaction.commit().await?;
        let mut by_id: HashMap<i64, WatchlistItem> = fetched.into_iter().map(|item| (item.id, item)).collect();
        Ok(Some(WatchedRunSlice {
            watchlist,
            items: run_ids.iter().filter_map(|id| by_id.remove(id)).collect(),
            prev_year,
            next_year,
        }))
    }
    pub(crate) async fn timeline_chunk_slice(
        &self,
        watchlist_id: i64,
        filters: &TimelineFilters,
        after: i64,
    ) -> Result<Option<TimelineChunkSlice>, DbErr> {
        let transaction = self.0.begin().await?;
        let Some(watchlist) = storage::watchlist(&transaction, watchlist_id).await? else {
            return Ok(None);
        };
        let mode = watchlist.item_order_mode;
        let normalized_query = filters.normalized_query();
        let stubs = storage::item_stubs(&transaction, watchlist_id, mode, &normalized_query).await?;
        if !stubs.iter().any(|stub| stub.id == after) {
            transaction.commit().await?;
            return Ok(Some(TimelineChunkSlice {
                watchlist,
                items: Vec::new(),
                default_focused: None,
                focus_exists: false,
                continues_year: false,
                next_after: None,
            }));
        }
        let focus = filters.focus.filter(|focus_id| stubs.iter().any(|stub| stub.id == *focus_id));
        let focus_slice: Vec<i64> = focus.into_iter().collect();
        let (start, end, next_after, continues_year) =
            slice_window(&stubs, filters.unwatched, &focus_slice, Some(after), |s| s.id, |s| s.is_watched, stub_year);
        let slice = &stubs[start..end];
        let eager_ids = eager_ids_for_chunk(slice, filters.unwatched, focus);
        let fetched = storage::items_by_ids(&transaction, watchlist_id, &eager_ids).await?;
        let default_focused =
            storage::default_focused_item(&transaction, watchlist_id, mode, &normalized_query, filters.unwatched)
                .await?;
        transaction.commit().await?;
        let mut by_id: HashMap<i64, WatchlistItem> = fetched.into_iter().map(|item| (item.id, item)).collect();
        let items = slice
            .iter()
            .map(|stub| by_id.remove(&stub.id).unwrap_or_else(|| collapsed_stub_item(watchlist_id, stub)))
            .collect();
        Ok(Some(TimelineChunkSlice {
            watchlist,
            items,
            default_focused,
            focus_exists: focus.is_some(),
            continues_year,
            next_after,
        }))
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

fn snapshot_from_limited_items(
    watchlist: WatchlistRecord,
    counts: ItemCounts,
    items: Vec<WatchlistItem>,
) -> WatchlistSnapshot {
    let next = items.iter().find(|item| item.is_unwatched()).cloned();
    let stats =
        summary::build_stats(counts.total_items, counts.watched_items, SummarySelection::new(next, items.first()));
    WatchlistSnapshot { watchlist: WatchlistSummary { watchlist, stats }, items }
}
fn watched_run_bounds(stubs: &[ItemStub], start_item_id: i64) -> Option<(usize, usize)> {
    let target = stubs.iter().position(|stub| stub.id == start_item_id)?;
    if !stubs[target].is_watched {
        return None;
    }
    let mut start = target;
    while start > 0 && stubs[start - 1].is_watched {
        start -= 1;
    }
    let mut end = target + 1;
    while end < stubs.len() && stubs[end].is_watched {
        end += 1;
    }
    Some((start, end))
}
fn eager_ids_for_chunk(slice: &[ItemStub], unwatched: bool, focus: Option<i64>) -> Vec<i64> {
    if !unwatched {
        return slice.iter().map(|stub| stub.id).collect();
    }
    let focused_run: HashSet<i64> = focus
        .and_then(|focus_id| watched_run_bounds(slice, focus_id))
        .map(|(start, end)| slice[start..end].iter().map(|stub| stub.id).collect())
        .unwrap_or_default();
    slice.iter().filter(|stub| !stub.is_watched || focused_run.contains(&stub.id)).map(|stub| stub.id).collect()
}
fn stub_year(stub: &ItemStub) -> &str {
    display_year_str(stub.release_date.as_deref().unwrap_or_default())
}
fn collapsed_stub_item(watchlist_id: i64, stub: &ItemStub) -> WatchlistItem {
    WatchlistItem {
        id: stub.id,
        watchlist_id,
        tmdb_id: String::new(),
        source: String::new(),
        media_type: MediaType::Movie,
        title: stub.title.clone(),
        parent_id: None,
        parent_title: None,
        season: None,
        episode: None,
        poster_path: None,
        release_date: stub.release_date.clone(),
        vote_average: None,
        runtime: None,
        custom_rank: None,
        is_watched: stub.is_watched,
        authors: None,
        added_at: String::new(),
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
