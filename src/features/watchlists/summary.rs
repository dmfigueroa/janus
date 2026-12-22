use super::snapshot::{WatchlistItem, WatchlistRecord};
use super::storage::{self, ItemCounts};
use super::{ItemOrderMode, MediaType, Watchlists};
use crate::database::entities::{watchlist_items, watchlist_stats, watchlists};
use sea_orm::{QuerySelect, TransactionTrait, prelude::*, sea_query::*};
use serde::Serialize;
use std::collections::HashMap;

const STATS_CHUNK_SIZE: usize = 400;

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
        WatchlistLifecycle::classify(self.stats.total_items, self.stats.watched_items, self.is_paused())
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

pub fn build_stats(total_items: i64, watched_items: i64, selection: SummarySelection) -> WatchlistStats {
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
    let next = items.iter().find(|item| item.is_unwatched()).cloned();
    build_stats(items.len() as i64, watched, SummarySelection::new(next, items.first()))
}

pub fn progress(total_items: i64, watched_items: i64) -> u64 {
    if total_items == 0 {
        0
    } else if total_items == watched_items {
        100
    } else {
        ((watched_items as f64 / total_items as f64 * 100.0).round()).min(99.0) as u64
    }
}

pub fn compare_recency(left: &WatchlistSummary, right: &WatchlistSummary) -> std::cmp::Ordering {
    left.watchlist.compare_recency(&right.watchlist)
}

pub(crate) struct CountedWatchlist {
    pub watchlist: WatchlistRecord,
    pub total_items: i64,
}

pub(crate) struct LightCountedWatchlist {
    pub id: i64,
    pub name: String,
    pub total_items: i64,
    pub custom: bool,
}

impl Watchlists {
    pub(crate) async fn records(&self) -> Result<Vec<WatchlistRecord>, DbErr> {
        storage::all_watchlists(&self.0).await
    }

    pub(crate) async fn counted_records_by_ids(&self, ids: &[i64]) -> Result<Vec<CountedWatchlist>, DbErr> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let transaction = self.0.begin().await?;
        let headers = watchlists::Entity::find()
            .filter(watchlists::Column::Id.is_in(ids.iter().copied()))
            .all(&transaction)
            .await?;
        let count_ids: Vec<i64> = headers.iter().map(|header| header.id).collect();
        let counts = counts_for(&transaction, &count_ids).await?;
        transaction.commit().await?;
        Ok(headers
            .into_iter()
            .map(|watchlist| CountedWatchlist {
                total_items: counts.get(&watchlist.id).map_or(0, |count| count.total_items),
                watchlist,
            })
            .collect())
    }

    pub(crate) async fn counted_records_for_move(
        &self,
        exclude_id: i64,
        lowercase_needle: &str,
        limit: Option<usize>,
        selected_id: Option<i64>,
    ) -> Result<Vec<LightCountedWatchlist>, DbErr> {
        let mut query = Query::select();
        query
            .column((watchlists::Entity, watchlists::Column::Id))
            .column((watchlists::Entity, watchlists::Column::Name))
            .column((watchlists::Entity, watchlists::Column::ItemOrderMode))
            .expr(Func::coalesce([
                Expr::col((watchlist_stats::Entity, watchlist_stats::Column::TotalItems)),
                Expr::val(0_i64),
            ]))
            .from(watchlists::Entity)
            .left_join(
                watchlist_stats::Entity,
                Expr::col((watchlist_stats::Entity, watchlist_stats::Column::WatchlistId))
                    .equals((watchlists::Entity, watchlists::Column::Id)),
            )
            .and_where(Expr::col((watchlists::Entity, watchlists::Column::Id)).ne(exclude_id))
            .order_by((watchlists::Entity, watchlists::Column::CreatedAt), Order::Desc)
            .order_by((watchlists::Entity, watchlists::Column::Id), Order::Desc);
        if lowercase_needle.is_empty()
            && let Some(max_rows) = limit
        {
            query.limit(max_rows as u64);
        }
        let rows = self.0.query_all(&query).await?;
        let mut out = Vec::with_capacity(limit.map_or(rows.len(), |max_rows| rows.len().min(max_rows)));
        for row in rows {
            let name: String = row.try_get_by_index(1)?;
            if !lowercase_needle.is_empty() && !contains_case_insensitive(&name, lowercase_needle) {
                continue;
            }
            let mode: ItemOrderMode = row.try_get_by_index(2)?;
            out.push(LightCountedWatchlist {
                id: row.try_get_by_index(0)?,
                name,
                total_items: row.try_get_by_index(3)?,
                custom: mode == ItemOrderMode::Custom,
            });
            if limit.is_some_and(|max_rows| out.len() >= max_rows) {
                break;
            }
        }
        if let Some(target_id) = selected_id.filter(|&id| id != exclude_id && out.iter().all(|entry| entry.id != id)) {
            let single = Query::select()
                .column((watchlists::Entity, watchlists::Column::Id))
                .column((watchlists::Entity, watchlists::Column::Name))
                .column((watchlists::Entity, watchlists::Column::ItemOrderMode))
                .expr(Func::coalesce([
                    Expr::col((watchlist_stats::Entity, watchlist_stats::Column::TotalItems)),
                    Expr::val(0_i64),
                ]))
                .from(watchlists::Entity)
                .left_join(
                    watchlist_stats::Entity,
                    Expr::col((watchlist_stats::Entity, watchlist_stats::Column::WatchlistId))
                        .equals((watchlists::Entity, watchlists::Column::Id)),
                )
                .and_where(Expr::col((watchlists::Entity, watchlists::Column::Id)).eq(target_id))
                .to_owned();
            if let Some(row) = self.0.query_one(&single).await? {
                let name: String = row.try_get_by_index(1)?;
                if lowercase_needle.is_empty() || contains_case_insensitive(&name, lowercase_needle) {
                    let mode: ItemOrderMode = row.try_get_by_index(2)?;
                    out.push(LightCountedWatchlist {
                        id: row.try_get_by_index(0)?,
                        name,
                        total_items: row.try_get_by_index(3)?,
                        custom: mode == ItemOrderMode::Custom,
                    });
                }
            }
        }
        Ok(out)
    }

    pub(crate) async fn light_editor_entries(&self) -> Result<Vec<(i64, String, i64)>, DbErr> {
        let query = Query::select()
            .column((watchlists::Entity, watchlists::Column::Id))
            .column((watchlists::Entity, watchlists::Column::Name))
            .expr(Func::coalesce([
                Expr::col((watchlist_stats::Entity, watchlist_stats::Column::TotalItems)),
                Expr::val(0_i64),
            ]))
            .from(watchlists::Entity)
            .left_join(
                watchlist_stats::Entity,
                Expr::col((watchlist_stats::Entity, watchlist_stats::Column::WatchlistId))
                    .equals((watchlists::Entity, watchlists::Column::Id)),
            )
            .order_by((watchlists::Entity, watchlists::Column::LastWatchedAt), Order::Asc)
            .order_by((watchlists::Entity, watchlists::Column::CreatedAt), Order::Asc)
            .order_by((watchlists::Entity, watchlists::Column::Id), Order::Asc)
            .to_owned();
        let rows = self.0.query_all(&query).await?;
        rows.into_iter()
            .map(|row| Ok((row.try_get_by_index(0)?, row.try_get_by_index(1)?, row.try_get_by_index(2)?)))
            .collect()
    }
}

pub(crate) fn contains_case_insensitive(haystack: &str, lowercase_needle: &str) -> bool {
    if haystack.is_ascii() && lowercase_needle.is_ascii() {
        let h = haystack.as_bytes();
        let n = lowercase_needle.as_bytes();
        if n.is_empty() {
            return true;
        }
        if n.len() > h.len() {
            return false;
        }
        h.windows(n.len()).any(|window| window.eq_ignore_ascii_case(n))
    } else {
        haystack.to_lowercase().contains(lowercase_needle)
    }
}

pub(crate) async fn sync_dirty_stats(database: &DatabaseConnection) -> Result<(), DbErr> {
    let has_dirty = watchlist_stats::Entity::find()
        .select_only()
        .column(watchlist_stats::Column::WatchlistId)
        .filter(watchlist_stats::Column::NextDirty.eq(true))
        .into_tuple::<i64>()
        .one(database)
        .await?
        .is_some();
    if !has_dirty {
        return Ok(());
    }
    let transaction = database.begin_with_options(storage::immediate()).await?;
    sync_dirty_stats_in(&transaction, None).await?;
    transaction.commit().await?;
    Ok(())
}

pub(crate) async fn sync_dirty_stats_in<C: ConnectionTrait>(
    connection: &C,
    scope_ids: Option<&[i64]>,
) -> Result<(), DbErr> {
    let mut dirty_query = Query::select();
    dirty_query
        .column((watchlist_stats::Entity, watchlist_stats::Column::WatchlistId))
        .column((watchlists::Entity, watchlists::Column::ItemOrderMode))
        .from(watchlist_stats::Entity)
        .inner_join(
            watchlists::Entity,
            Expr::col((watchlists::Entity, watchlists::Column::Id))
                .equals((watchlist_stats::Entity, watchlist_stats::Column::WatchlistId)),
        )
        .and_where(Expr::col((watchlist_stats::Entity, watchlist_stats::Column::NextDirty)).eq(true));
    if let Some(ids) = scope_ids {
        if ids.is_empty() {
            return Ok(());
        }
        dirty_query.and_where(
            Expr::col((watchlist_stats::Entity, watchlist_stats::Column::WatchlistId)).is_in(ids.iter().copied()),
        );
    }
    let dirty_rows = connection.query_all(&dirty_query).await?;
    if dirty_rows.is_empty() {
        return Ok(());
    }
    let (mut release_ids, mut custom_ids) = (Vec::new(), Vec::new());
    for row in dirty_rows {
        let id: i64 = row.try_get_by_index(0)?;
        let mode: ItemOrderMode = row.try_get_by_index(1)?;
        match mode {
            ItemOrderMode::Release => release_ids.push(id),
            ItemOrderMode::Custom => custom_ids.push(id),
        }
    }
    for (mode, ids) in [(ItemOrderMode::Release, release_ids), (ItemOrderMode::Custom, custom_ids)] {
        for chunk in ids.chunks(STATS_CHUNK_SIZE) {
            let selected_expr = pick_summary_item_id(mode);
            let select_pairs = Query::select()
                .column((watchlists::Entity, watchlists::Column::Id))
                .expr_as(selected_expr, Alias::new("cover_id"))
                .from(watchlists::Entity)
                .and_where(Expr::col((watchlists::Entity, watchlists::Column::Id)).is_in(chunk.iter().copied()))
                .to_owned();
            let pair_rows = connection.query_all(&select_pairs).await?;
            let mut cover_by_wl: HashMap<i64, Option<i64>> = HashMap::with_capacity(pair_rows.len());
            let mut cover_ids = Vec::with_capacity(pair_rows.len());
            for row in pair_rows {
                let wl_id: i64 = row.try_get_by_index(0)?;
                let cover_id: Option<i64> = row.try_get_by_index(1)?;
                cover_by_wl.insert(wl_id, cover_id);
                if let Some(item_id) = cover_id {
                    cover_ids.push(item_id);
                }
            }
            let item_meta: HashMap<i64, (bool, MediaType)> = if cover_ids.is_empty() {
                HashMap::new()
            } else {
                watchlist_items::Entity::find()
                    .select_only()
                    .columns([
                        watchlist_items::Column::Id,
                        watchlist_items::Column::IsWatched,
                        watchlist_items::Column::MediaType,
                    ])
                    .filter(watchlist_items::Column::Id.is_in(cover_ids))
                    .into_tuple::<(i64, bool, MediaType)>()
                    .all(connection)
                    .await?
                    .into_iter()
                    .map(|(id, is_watched, media_type)| (id, (is_watched, media_type)))
                    .collect()
            };
            let mut cover_case = CaseStatement::new();
            let mut next_id_case = CaseStatement::new();
            let mut next_media_case = CaseStatement::new();
            for &wl_id in chunk {
                let cover_id = cover_by_wl.get(&wl_id).copied().flatten();
                let (next_id, next_media) = cover_id
                    .and_then(|item_id| {
                        item_meta.get(&item_id).copied().filter(|(watched, _)| !*watched).map(|(_, m)| (item_id, m))
                    })
                    .map_or((None, None), |(item_id, media)| (Some(item_id), Some(media.as_str())));
                let cond = Expr::col(watchlist_stats::Column::WatchlistId).eq(wl_id);
                cover_case = cover_case.case(cond.clone(), cover_id);
                next_id_case = next_id_case.case(cond.clone(), next_id);
                next_media_case = next_media_case.case(cond, next_media);
            }
            watchlist_stats::Entity::update_many()
                .col_expr(watchlist_stats::Column::CoverItemId, cover_case.into())
                .col_expr(watchlist_stats::Column::NextItemId, next_id_case.into())
                .col_expr(watchlist_stats::Column::NextMediaType, next_media_case.into())
                .col_expr(watchlist_stats::Column::NextDirty, Expr::val(false))
                .filter(watchlist_stats::Column::WatchlistId.is_in(chunk.iter().copied()))
                .exec(connection)
                .await?;
        }
    }
    Ok(())
}

pub(crate) async fn all_counts<C: ConnectionTrait>(database: &C) -> Result<HashMap<i64, ItemCounts>, DbErr> {
    use watchlist_stats::{Column, Entity};
    let rows: Vec<(i64, i64, i64)> = Entity::find()
        .select_only()
        .columns([Column::WatchlistId, Column::TotalItems, Column::WatchedItems])
        .into_tuple()
        .all(database)
        .await?;
    Ok(rows
        .into_iter()
        .map(|(id, total_items, watched_items)| (id, ItemCounts { total_items, watched_items }))
        .collect())
}

pub(crate) async fn counts_for<C: ConnectionTrait>(
    database: &C,
    watchlist_ids: &[i64],
) -> Result<HashMap<i64, ItemCounts>, DbErr> {
    use watchlist_stats::{Column, Entity};
    if watchlist_ids.is_empty() {
        return Ok(HashMap::new());
    }
    if watchlist_ids.len() >= 500 {
        return all_counts(database).await;
    }
    let rows: Vec<(i64, i64, i64)> = Entity::find()
        .select_only()
        .columns([Column::WatchlistId, Column::TotalItems, Column::WatchedItems])
        .filter(Column::WatchlistId.is_in(watchlist_ids.iter().copied()))
        .into_tuple()
        .all(database)
        .await?;
    Ok(rows
        .into_iter()
        .map(|(id, total_items, watched_items)| (id, ItemCounts { total_items, watched_items }))
        .collect())
}

pub(crate) async fn has_unwatched_item<C: ConnectionTrait>(database: &C, watchlist_id: i64) -> Result<bool, DbErr> {
    use watchlist_stats::{Column, Entity};
    let row: Option<(i64, i64)> = Entity::find_by_id(watchlist_id)
        .select_only()
        .columns([Column::TotalItems, Column::WatchedItems])
        .into_tuple()
        .one(database)
        .await?;
    Ok(row.is_some_and(|(total, watched)| total > watched))
}

fn pick_summary_item_id(mode: ItemOrderMode) -> SimpleExpr {
    use watchlist_items::{Column, Entity};
    let mut pick_id = Query::select();
    pick_id
        .column((Entity, Column::Id))
        .from(Entity)
        .and_where(Expr::col((Entity, Column::WatchlistId)).equals((watchlists::Entity, watchlists::Column::Id)))
        .order_by((Entity, Column::IsWatched), Order::Asc)
        .limit(1);
    for expr in mode.order_exprs() {
        pick_id.order_by_expr(expr, Order::Asc);
    }
    SimpleExpr::SubQuery(None, Box::new(SubQueryStatement::SelectStatement(pick_id)))
}

async fn summary_selections_uncached<C: ConnectionTrait>(
    database: &C,
    watchlist_ids: &[i64],
) -> Result<HashMap<i64, WatchlistItem>, DbErr> {
    if watchlist_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let chosen_id = CaseStatement::new()
        .case(
            Expr::col((watchlists::Entity, watchlists::Column::ItemOrderMode)).eq(ItemOrderMode::Custom.as_str()),
            pick_summary_item_id(ItemOrderMode::Custom),
        )
        .finally(pick_summary_item_id(ItemOrderMode::Release));
    let selected_ids = Query::select()
        .expr(chosen_id)
        .from(watchlists::Entity)
        .and_where(Expr::col((watchlists::Entity, watchlists::Column::Id)).is_in(watchlist_ids.iter().copied()))
        .to_owned();
    let rows = watchlist_items::Entity::find()
        .filter(Expr::col((watchlist_items::Entity, watchlist_items::Column::Id)).in_subquery(selected_ids))
        .all(database)
        .await?;
    Ok(rows.into_iter().map(|item| (item.watchlist_id, item)).collect())
}

async fn summary_selections<C: ConnectionTrait>(
    database: &C,
    watchlist_ids: &[i64],
) -> Result<HashMap<i64, WatchlistItem>, DbErr> {
    use watchlist_stats::{Column, Entity};
    if watchlist_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut cover_ids = Vec::with_capacity(watchlist_ids.len());
    let mut dirty_ids = Vec::new();
    for chunk in watchlist_ids.chunks(STATS_CHUNK_SIZE) {
        let rows: Vec<(i64, Option<i64>, bool)> = Entity::find()
            .select_only()
            .columns([Column::WatchlistId, Column::CoverItemId, Column::NextDirty])
            .filter(Column::WatchlistId.is_in(chunk.iter().copied()))
            .into_tuple()
            .all(database)
            .await?;
        for (wl_id, cover_id, dirty) in rows {
            if dirty {
                dirty_ids.push(wl_id);
            } else if let Some(item_id) = cover_id {
                cover_ids.push(item_id);
            }
        }
    }
    let mut result = HashMap::with_capacity(watchlist_ids.len());
    for chunk in cover_ids.chunks(STATS_CHUNK_SIZE) {
        for item in watchlist_items::Entity::find()
            .filter(watchlist_items::Column::Id.is_in(chunk.iter().copied()))
            .all(database)
            .await?
        {
            result.insert(item.watchlist_id, item);
        }
    }
    if !dirty_ids.is_empty() {
        for chunk in dirty_ids.chunks(STATS_CHUNK_SIZE) {
            result.extend(summary_selections_uncached(database, chunk).await?);
        }
    }
    Ok(result)
}

pub(crate) async fn all_summaries_in<C: ConnectionTrait>(database: &C) -> Result<Vec<WatchlistSummary>, DbErr> {
    let headers = storage::all_watchlists(database).await?;
    let ids: Vec<i64> = headers.iter().map(|header| header.id).collect();
    hydrate(database, headers, &ids).await
}

pub(crate) async fn summaries_by_ids<C: ConnectionTrait>(
    database: &C,
    ids: &[i64],
) -> Result<Vec<WatchlistSummary>, DbErr> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let headers =
        watchlists::Entity::find().filter(watchlists::Column::Id.is_in(ids.iter().copied())).all(database).await?;
    hydrate(database, headers, ids).await
}

pub(crate) async fn hydrate<C: ConnectionTrait>(
    database: &C,
    headers: Vec<WatchlistRecord>,
    ids: &[i64],
) -> Result<Vec<WatchlistSummary>, DbErr> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let counts = counts_for(database, ids).await?;
    hydrate_with_counts(database, headers, &counts, ids).await
}

pub(crate) async fn hydrate_with_counts<C: ConnectionTrait>(
    database: &C,
    headers: Vec<WatchlistRecord>,
    counts: &HashMap<i64, ItemCounts>,
    ids: &[i64],
) -> Result<Vec<WatchlistSummary>, DbErr> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut headers_by_id: HashMap<_, _> = headers.into_iter().map(|header| (header.id, header)).collect();
    let non_empty_ids: Vec<i64> = ids
        .iter()
        .copied()
        .filter(|id| counts.get(id).is_some_and(|count| count.total_items > 0) && headers_by_id.contains_key(id))
        .collect();
    let mut selections = summary_selections(database, &non_empty_ids).await?;
    Ok(ids
        .iter()
        .filter_map(|id| {
            let watchlist = headers_by_id.remove(id)?;
            let counts = counts.get(id).copied().unwrap_or_default();
            let selection = selections
                .remove(id)
                .map(SummarySelection::from_selected_item)
                .unwrap_or_else(|| SummarySelection::new(None, None));
            Some(WatchlistSummary {
                watchlist,
                stats: build_stats(counts.total_items, counts.watched_items, selection),
            })
        })
        .collect())
}
