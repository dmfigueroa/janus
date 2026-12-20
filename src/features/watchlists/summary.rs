use super::snapshot::{WatchlistItem, WatchlistRecord};
use super::storage::{self, ItemCounts};
use super::{ItemOrderMode, MediaType, Watchlists};
use crate::database::entities::{watchlist_items, watchlists};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, Order, QueryFilter, QuerySelect, TransactionTrait,
    sea_query::{CaseStatement, Expr, ExprTrait, Func, Query, SimpleExpr, SubQueryStatement},
};
use serde::Serialize;
use std::collections::HashMap;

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

impl Watchlists {
    pub(crate) async fn records(&self) -> Result<Vec<WatchlistRecord>, DbErr> {
        storage::all_watchlists(&self.0).await
    }
    async fn load_counted(
        &self,
        filter_ids: Option<&[i64]>,
        transform: impl FnOnce(Vec<WatchlistRecord>) -> Vec<WatchlistRecord>,
    ) -> Result<Vec<CountedWatchlist>, DbErr> {
        if filter_ids.is_some_and(<[i64]>::is_empty) {
            return Ok(Vec::new());
        }
        let transaction = self.0.begin().await?;
        let headers = match filter_ids {
            Some(ids) => {
                watchlists::Entity::find()
                    .filter(watchlists::Column::Id.is_in(ids.iter().copied()))
                    .all(&transaction)
                    .await?
            }
            None => storage::all_watchlists(&transaction).await?,
        };
        let headers = transform(headers);
        let ids: Vec<i64> = headers.iter().map(|header| header.id).collect();
        let counts = counts_for(&transaction, &ids).await?;
        transaction.commit().await?;
        Ok(headers
            .into_iter()
            .map(|watchlist| CountedWatchlist {
                total_items: counts.get(&watchlist.id).map_or(0, |count| count.total_items),
                watchlist,
            })
            .collect())
    }
    pub(crate) async fn counted_records(&self) -> Result<Vec<CountedWatchlist>, DbErr> {
        self.load_counted(None, |mut headers| {
            headers.sort_by(WatchlistRecord::compare_recency);
            headers
        })
        .await
    }
    pub(crate) async fn counted_records_by_ids(&self, ids: &[i64]) -> Result<Vec<CountedWatchlist>, DbErr> {
        self.load_counted(Some(ids), |headers| headers).await
    }
    pub(crate) async fn counted_records_for_move(
        &self,
        exclude_id: i64,
        lowercase_needle: &str,
    ) -> Result<Vec<CountedWatchlist>, DbErr> {
        self.load_counted(None, |headers| {
            let mut headers: Vec<_> = headers
                .into_iter()
                .filter(|w| {
                    w.id != exclude_id
                        && (lowercase_needle.is_empty() || w.name.to_lowercase().contains(lowercase_needle))
                })
                .collect();
            headers.sort_by(|left, right| right.created_at.cmp(&left.created_at).then_with(|| right.id.cmp(&left.id)));
            headers
        })
        .await
    }
}

pub(crate) async fn counts_for<C: ConnectionTrait>(
    database: &C,
    watchlist_ids: &[i64],
) -> Result<HashMap<i64, ItemCounts>, DbErr> {
    use watchlist_items::Column;
    if watchlist_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let watched_case = Expr::case(Expr::col(Column::IsWatched), 1).finally(0);
    let rows: Vec<(i64, i64, i64)> = watchlist_items::Entity::find()
        .select_only()
        .column(Column::WatchlistId)
        .column_as(Column::Id.count(), "total")
        .expr_as(Func::sum(watched_case), "watched")
        .filter(Column::WatchlistId.is_in(watchlist_ids.iter().copied()))
        .group_by(Column::WatchlistId)
        .into_tuple()
        .all(database)
        .await?;
    Ok(rows
        .into_iter()
        .map(|(id, total_items, watched_items)| (id, ItemCounts { total_items, watched_items }))
        .collect())
}

pub(crate) async fn has_unwatched_item<C: ConnectionTrait>(database: &C, watchlist_id: i64) -> Result<bool, DbErr> {
    use watchlist_items::Column;
    Ok(watchlist_items::Entity::find()
        .select_only()
        .column(Column::Id)
        .filter(Column::WatchlistId.eq(watchlist_id))
        .filter(Column::IsWatched.eq(false))
        .into_tuple::<i64>()
        .one(database)
        .await?
        .is_some())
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

async fn summary_selections<C: ConnectionTrait>(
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
