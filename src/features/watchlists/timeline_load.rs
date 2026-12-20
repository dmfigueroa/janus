use sea_orm::{DbErr, TransactionTrait};
use std::collections::{HashMap, HashSet};

use super::format::display_year_str;
use super::storage::{self, ItemCounts, ItemStub};
use super::summary::{self, SummarySelection, WatchlistSummary};
use super::timeline::{CHUNK_SIZE, TimelineFilters, previous_chunk_ends_in_year};
use super::{MediaType, WatchlistItem, WatchlistRecord, WatchlistSnapshot, Watchlists};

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

impl TimelineChunkSlice {
    fn empty(watchlist: WatchlistRecord) -> Self {
        Self {
            watchlist,
            items: Vec::new(),
            default_focused: None,
            focus_exists: false,
            continues_year: false,
            next_after: None,
        }
    }
}

struct ChunkWindow<'a> {
    slice: &'a [ItemStub],
    focus: Option<i64>,
    continues_year: bool,
    next_after: Option<i64>,
}

impl Watchlists {
    pub(crate) async fn initial_snapshot(
        &self,
        id: i64,
        initial_rows: u64,
    ) -> Result<Option<WatchlistSnapshot>, DbErr> {
        let transaction = self.0.begin().await?;
        let Some(watchlist) = storage::watchlist(&transaction, id).await? else {
            return Ok(None);
        };
        let counts = storage::counts_for(&transaction, &[id])
            .await?
            .remove(&id)
            .unwrap_or_default();
        let read_limit = Some(initial_rows + counts.watched_items as u64 + 1);
        let items = storage::items(&transaction, id, watchlist.item_order_mode, read_limit).await?;
        transaction.commit().await?;
        Ok(Some(snapshot_from_limited_items(watchlist, counts, items)))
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
        let mode = watchlist.item_order_mode;
        let normalized_query = query.trim().to_ascii_lowercase();
        let stubs =
            storage::item_stubs(&transaction, watchlist_id, mode, &normalized_query).await?;
        let Some(bounds) = watched_run_bounds(&stubs, start_item_id) else {
            transaction.commit().await?;
            return Ok(Some(WatchedRunSlice {
                watchlist,
                items: Vec::new(),
                prev_year: None,
                next_year: None,
            }));
        };
        let run_ids: Vec<i64> = stubs[bounds.start..bounds.end]
            .iter()
            .map(|stub| stub.id)
            .collect();
        let prev_year = bounds
            .start
            .checked_sub(1)
            .map(|index| stub_year(&stubs[index]).to_owned());
        let next_year = stubs.get(bounds.end).map(|stub| stub_year(stub).to_owned());
        let fetched = storage::items_by_ids(&transaction, watchlist_id, &run_ids).await?;
        transaction.commit().await?;
        Ok(Some(WatchedRunSlice {
            watchlist,
            items: reorder_by_ids(&run_ids, fetched),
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
        let stubs =
            storage::item_stubs(&transaction, watchlist_id, mode, &normalized_query).await?;
        let Some(window) = plan_chunk_window(&stubs, filters, after) else {
            transaction.commit().await?;
            return Ok(Some(TimelineChunkSlice::empty(watchlist)));
        };
        let eager_ids = eager_ids_for_chunk(window.slice, filters.unwatched, window.focus);
        let fetched = storage::items_by_ids(&transaction, watchlist_id, &eager_ids).await?;
        let default_focused = storage::default_focused_item(
            &transaction,
            watchlist_id,
            mode,
            &normalized_query,
            filters.unwatched,
        )
        .await?;
        transaction.commit().await?;
        Ok(Some(TimelineChunkSlice {
            watchlist,
            items: hydrate_chunk_items(watchlist_id, window.slice, fetched),
            default_focused,
            focus_exists: window.focus.is_some(),
            continues_year: window.continues_year,
            next_after: window.next_after,
        }))
    }
}

pub(super) fn snapshot_from_limited_items(
    watchlist: WatchlistRecord,
    counts: ItemCounts,
    items: Vec<WatchlistItem>,
) -> WatchlistSnapshot {
    let next = items.iter().find(|item| item.is_unwatched()).cloned();
    let stats = summary::build_stats(
        counts.total_items,
        counts.watched_items,
        SummarySelection::new(next, items.first()),
    );
    WatchlistSnapshot {
        watchlist: WatchlistSummary { watchlist, stats },
        items,
    }
}

fn plan_chunk_window<'a>(
    stubs: &'a [ItemStub],
    filters: &TimelineFilters,
    after: i64,
) -> Option<ChunkWindow<'a>> {
    let after_index = stubs.iter().position(|stub| stub.id == after)?;
    let remaining = &stubs[after_index + 1..];
    let focus = filters
        .focus
        .filter(|focus_id| stubs.iter().any(|stub| stub.id == *focus_id));
    let minimum = remaining
        .iter()
        .rposition(|stub| focus == Some(stub.id))
        .map_or(0, |index| index + 1);
    let boundary = remaining
        .iter()
        .enumerate()
        .filter(|(_, stub)| !filters.unwatched || !stub.is_watched)
        .skip(CHUNK_SIZE)
        .find(|(index, _)| *index >= minimum);
    let count = boundary.map_or(remaining.len(), |(index, _)| index);
    let slice = &remaining[..count];
    Some(ChunkWindow {
        slice,
        focus,
        continues_year: slice.first().is_some_and(|first| {
            previous_chunk_ends_in_year(
                &stubs[..=after_index],
                stub_year(first),
                filters.unwatched,
                |stub| stub.is_watched,
                stub_year,
            )
        }),
        next_after: boundary.map(|_| slice[count - 1].id),
    })
}

fn reorder_by_ids(ordered_ids: &[i64], fetched: Vec<WatchlistItem>) -> Vec<WatchlistItem> {
    let mut by_id: HashMap<i64, WatchlistItem> =
        fetched.into_iter().map(|item| (item.id, item)).collect();
    ordered_ids
        .iter()
        .filter_map(|id| by_id.remove(id))
        .collect()
}

fn hydrate_chunk_items(
    watchlist_id: i64,
    slice: &[ItemStub],
    fetched: Vec<WatchlistItem>,
) -> Vec<WatchlistItem> {
    let mut by_id: HashMap<i64, WatchlistItem> =
        fetched.into_iter().map(|item| (item.id, item)).collect();
    slice
        .iter()
        .map(|stub| {
            by_id
                .remove(&stub.id)
                .unwrap_or_else(|| collapsed_stub_item(watchlist_id, stub))
        })
        .collect()
}

struct WatchedRunBounds {
    start: usize,
    end: usize,
}

fn watched_run_bounds(stubs: &[ItemStub], start_item_id: i64) -> Option<WatchedRunBounds> {
    let target_index = stubs.iter().position(|stub| stub.id == start_item_id)?;
    if !stubs[target_index].is_watched {
        return None;
    }
    let mut start = target_index;
    while start > 0 && stubs[start - 1].is_watched {
        start -= 1;
    }
    let mut end = target_index + 1;
    while end < stubs.len() && stubs[end].is_watched {
        end += 1;
    }
    Some(WatchedRunBounds { start, end })
}

fn watched_run_ids(stubs: &[ItemStub], start_item_id: i64) -> Option<Vec<i64>> {
    let bounds = watched_run_bounds(stubs, start_item_id)?;
    Some(
        stubs[bounds.start..bounds.end]
            .iter()
            .map(|stub| stub.id)
            .collect(),
    )
}

fn eager_ids_for_chunk(slice: &[ItemStub], unwatched: bool, focus: Option<i64>) -> Vec<i64> {
    if !unwatched {
        return slice.iter().map(|stub| stub.id).collect();
    }
    let focused_run: HashSet<i64> = focus
        .and_then(|focus_id| watched_run_ids(slice, focus_id))
        .into_iter()
        .flatten()
        .collect();
    slice
        .iter()
        .filter(|stub| !stub.is_watched || focused_run.contains(&stub.id))
        .map(|stub| stub.id)
        .collect()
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
