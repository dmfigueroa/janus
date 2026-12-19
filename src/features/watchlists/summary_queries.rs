use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, Order, QueryFilter, QuerySelect,
    sea_query::{CaseStatement, Expr, ExprTrait, Func, Query, SimpleExpr, SubQueryStatement},
};
use std::collections::HashMap;

use crate::database::entities::{watchlist_items, watchlists};

use super::ItemOrderMode;
use super::snapshot::{WatchlistItem, WatchlistRecord};
use super::storage::{self, ItemCounts};
use super::summary::{self, SummarySelection, WatchlistSummary};

pub(crate) async fn counts_for<C: ConnectionTrait>(
    database: &C,
    watchlist_ids: &[i64],
) -> Result<HashMap<i64, ItemCounts>, DbErr> {
    if watchlist_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let watched_case = Expr::case(Expr::col(watchlist_items::Column::IsWatched), 1).finally(0);
    let rows: Vec<(i64, i64, i64)> = watchlist_items::Entity::find()
        .select_only()
        .column(watchlist_items::Column::WatchlistId)
        .column_as(watchlist_items::Column::Id.count(), "total")
        .expr_as(Func::sum(watched_case), "watched")
        .filter(watchlist_items::Column::WatchlistId.is_in(watchlist_ids.iter().copied()))
        .group_by(watchlist_items::Column::WatchlistId)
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

pub(crate) async fn total_counts_for<C: ConnectionTrait>(
    database: &C,
    watchlist_ids: &[i64],
) -> Result<HashMap<i64, i64>, DbErr> {
    if watchlist_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(i64, i64)> = watchlist_items::Entity::find()
        .select_only()
        .column(watchlist_items::Column::WatchlistId)
        .column_as(watchlist_items::Column::Id.count(), "total")
        .filter(watchlist_items::Column::WatchlistId.is_in(watchlist_ids.iter().copied()))
        .group_by(watchlist_items::Column::WatchlistId)
        .into_tuple()
        .all(database)
        .await?;
    Ok(rows.into_iter().collect())
}

pub(crate) async fn total_counts_all<C: ConnectionTrait>(
    database: &C,
) -> Result<HashMap<i64, i64>, DbErr> {
    let rows: Vec<(i64, i64)> = watchlist_items::Entity::find()
        .select_only()
        .column(watchlist_items::Column::WatchlistId)
        .column_as(watchlist_items::Column::Id.count(), "total")
        .group_by(watchlist_items::Column::WatchlistId)
        .into_tuple()
        .all(database)
        .await?;
    Ok(rows.into_iter().collect())
}

pub(crate) async fn has_unwatched_item<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
) -> Result<bool, DbErr> {
    let found = watchlist_items::Entity::find()
        .select_only()
        .column(watchlist_items::Column::Id)
        .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
        .filter(watchlist_items::Column::IsWatched.eq(false))
        .into_tuple::<i64>()
        .one(database)
        .await?;
    Ok(found.is_some())
}

fn pick_summary_item_id(mode: ItemOrderMode) -> SimpleExpr {
    let mut pick_id = Query::select();
    pick_id
        .column((watchlist_items::Entity, watchlist_items::Column::Id))
        .from(watchlist_items::Entity)
        .and_where(
            Expr::col((
                watchlist_items::Entity,
                watchlist_items::Column::WatchlistId,
            ))
            .equals((watchlists::Entity, watchlists::Column::Id)),
        )
        .order_by(
            (watchlist_items::Entity, watchlist_items::Column::IsWatched),
            Order::Asc,
        )
        .limit(1);
    for expr in mode.order_exprs() {
        pick_id.order_by_expr(expr, Order::Asc);
    }
    SimpleExpr::SubQuery(None, Box::new(SubQueryStatement::SelectStatement(pick_id)))
}

pub(crate) async fn summary_selections<C: ConnectionTrait>(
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
    let ids = headers.iter().map(|header| header.id).collect::<Vec<_>>();
    hydrate(database, headers, &ids).await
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
    let mut headers_by_id = headers
        .into_iter()
        .map(|header| (header.id, header))
        .collect::<HashMap<_, _>>();
    let non_empty_ids: Vec<i64> = ids
        .iter()
        .copied()
        .filter(|id| {
            counts.get(id).is_some_and(|count| count.total_items > 0)
                && headers_by_id.contains_key(id)
        })
        .collect();
    let mut selections = summary_selections(database, &non_empty_ids).await?;
    Ok(ids
        .iter()
        .filter_map(|id| {
            let header = headers_by_id.remove(id)?;
            let counts = counts.get(id).copied().unwrap_or(ItemCounts {
                total_items: 0,
                watched_items: 0,
            });
            let selection = selections
                .remove(id)
                .map(SummarySelection::from_selected_item);
            Some(WatchlistSummary {
                watchlist: header,
                stats: summary::build_stats(
                    counts.total_items,
                    counts.watched_items,
                    selection.unwrap_or_else(|| SummarySelection::new(None, None)),
                ),
            })
        })
        .collect())
}
