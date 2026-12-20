use super::snapshot::{WatchlistItem, WatchlistRecord};
use super::storage::{self, ItemCounts};
use super::summary::{self, SummarySelection, WatchlistSummary};
use super::{ItemOrderMode, Watchlists};
use crate::database::entities::{watchlist_items, watchlists};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, Order, QueryFilter, QuerySelect,
    TransactionTrait,
    sea_query::{CaseStatement, Expr, ExprTrait, Func, Query, SimpleExpr, SubQueryStatement},
};
use std::collections::HashMap;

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
            .map(|watchlist| {
                let total_items = counts
                    .get(&watchlist.id)
                    .map_or(0, |count| count.total_items);
                CountedWatchlist {
                    watchlist,
                    total_items,
                }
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

    pub(crate) async fn counted_records_by_ids(
        &self,
        ids: &[i64],
    ) -> Result<Vec<CountedWatchlist>, DbErr> {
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
                        && (lowercase_needle.is_empty()
                            || w.name.to_lowercase().contains(lowercase_needle))
                })
                .collect();
            headers.sort_by(|l, r| {
                r.created_at
                    .cmp(&l.created_at)
                    .then_with(|| r.id.cmp(&l.id))
            });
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
        .map(|(id, total_items, watched_items)| {
            (
                id,
                ItemCounts {
                    total_items,
                    watched_items,
                },
            )
        })
        .collect())
}

pub(crate) async fn has_unwatched_item<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
) -> Result<bool, DbErr> {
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
        .and_where(
            Expr::col((Entity, Column::WatchlistId))
                .equals((watchlists::Entity, watchlists::Column::Id)),
        )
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
            Expr::col((watchlists::Entity, watchlists::Column::ItemOrderMode))
                .eq(ItemOrderMode::Custom.as_str()),
            pick_summary_item_id(ItemOrderMode::Custom),
        )
        .finally(pick_summary_item_id(ItemOrderMode::Release));
    let selected_ids = Query::select()
        .expr(chosen_id)
        .from(watchlists::Entity)
        .and_where(
            Expr::col((watchlists::Entity, watchlists::Column::Id))
                .is_in(watchlist_ids.iter().copied()),
        )
        .to_owned();
    let rows = watchlist_items::Entity::find()
        .filter(
            Expr::col((watchlist_items::Entity, watchlist_items::Column::Id))
                .in_subquery(selected_ids),
        )
        .all(database)
        .await?;
    Ok(rows
        .into_iter()
        .map(|item| (item.watchlist_id, item))
        .collect())
}

pub(crate) async fn all_summaries_in<C: ConnectionTrait>(
    database: &C,
) -> Result<Vec<WatchlistSummary>, DbErr> {
    let headers = storage::all_watchlists(database).await?;
    let ids: Vec<i64> = headers.iter().map(|h| h.id).collect();
    hydrate(database, headers, &ids).await
}

pub(crate) async fn summaries_by_ids<C: ConnectionTrait>(
    database: &C,
    ids: &[i64],
) -> Result<Vec<WatchlistSummary>, DbErr> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let headers = watchlists::Entity::find()
        .filter(watchlists::Column::Id.is_in(ids.iter().copied()))
        .all(database)
        .await?;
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
    let mut headers_by_id: HashMap<_, _> = headers.into_iter().map(|h| (h.id, h)).collect();
    let non_empty_ids: Vec<i64> = ids
        .iter()
        .copied()
        .filter(|id| {
            counts.get(id).is_some_and(|c| c.total_items > 0) && headers_by_id.contains_key(id)
        })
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
                stats: summary::build_stats(counts.total_items, counts.watched_items, selection),
            })
        })
        .collect())
}
