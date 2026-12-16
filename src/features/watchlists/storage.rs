use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, FromQueryResult, Order, QueryFilter,
    QuerySelect, SqliteTransactionMode, TransactionOptions, UpdateMany,
    sea_query::{
        Alias, Asterisk, Expr, ExprTrait, Func, Query, SimpleExpr, SubQueryStatement,
        WindowStatement,
    },
};
use std::collections::HashMap;

use crate::database::entities::{watchlist_items, watchlists};

use super::ItemOrderMode;
use super::snapshot::{WatchlistItem, WatchlistRecord};

#[derive(Clone, Copy)]
pub(super) struct ItemCounts {
    pub total_items: i64,
    pub watched_items: i64,
}

pub(crate) fn immediate() -> TransactionOptions {
    TransactionOptions {
        sqlite_transaction_mode: Some(SqliteTransactionMode::Immediate),
        ..TransactionOptions::default()
    }
}

pub(super) const ROTATION_STAMP_FORMAT: &str = "%Y-%m-%d %H:%M:%f";

// v1 binds new watchlists to the back of the global rotation with the same
// millisecond-monotonic timestamp expression used for watched/skipped lists.
pub(super) fn next_rotation_position() -> SimpleExpr {
    let max_watched = Query::select()
        .expr(Func::max(
            Func::cust("julianday").arg(Expr::col(watchlists::Column::LastWatchedAt)),
        ))
        .from(watchlists::Entity)
        .to_owned();
    let next_slot = SimpleExpr::from(Func::coalesce([
        SimpleExpr::SubQuery(
            None,
            Box::new(SubQueryStatement::SelectStatement(max_watched)),
        ),
        Expr::val(0),
    ]))
    .add(Expr::val(1.0_f64).div(Expr::val(86_400_000.0_f64)));
    let max_day = Func::cust("MAX")
        .arg(Func::cust("julianday").arg("now"))
        .arg(next_slot);
    Func::cust("strftime")
        .arg(ROTATION_STAMP_FORMAT)
        .arg(max_day)
        .into()
}

pub(crate) async fn read_next_rotation_position<C: ConnectionTrait>(
    database: &C,
) -> Result<String, DbErr> {
    let select = Query::select().expr(next_rotation_position()).to_owned();
    let row = database
        .query_one(&select)
        .await?
        .ok_or_else(|| DbErr::Custom("Missing next rotation position".to_owned()))?;
    row.try_get_by_index(0)
}

pub(super) fn update_watchlists() -> UpdateMany<watchlists::Entity> {
    watchlists::Entity::update_many()
        .col_expr(watchlists::Column::UpdatedAt, Expr::current_timestamp())
}

pub(super) fn next_last_added_stamp() -> SimpleExpr {
    let latest_added = Query::select()
        .expr(Func::max(Func::cust("julianday").arg(Func::coalesce([
            Expr::col(watchlists::Column::LastItemAddedAt),
            Expr::col(watchlists::Column::CreatedAt),
        ]))))
        .from(watchlists::Entity)
        .to_owned();
    let next_slot = SimpleExpr::from(Func::coalesce([
        SimpleExpr::SubQuery(
            None,
            Box::new(SubQueryStatement::SelectStatement(latest_added)),
        ),
        Expr::val(0),
    ]))
    .add(Expr::val(1.0_f64).div(Expr::val(86_400_000.0_f64)));
    let max_day = Func::cust("MAX")
        .arg(Func::cust("julianday").arg("now"))
        .arg(next_slot);
    Func::cust("strftime")
        .arg(ROTATION_STAMP_FORMAT)
        .arg(max_day)
        .into()
}

pub(super) async fn stamp_last_added(
    transaction: &impl ConnectionTrait,
    watchlist_id: i64,
) -> Result<(), DbErr> {
    update_watchlists()
        .col_expr(watchlists::Column::LastItemAddedAt, next_last_added_stamp())
        .filter(watchlists::Column::Id.eq(watchlist_id))
        .exec(transaction)
        .await?;
    Ok(())
}

pub(super) async fn watchlist<C: ConnectionTrait>(
    database: &C,
    id: i64,
) -> Result<Option<WatchlistRecord>, DbErr> {
    watchlists::Entity::find_by_id(id).one(database).await
}

pub(super) async fn all_watchlists<C: ConnectionTrait>(
    database: &C,
) -> Result<Vec<WatchlistRecord>, DbErr> {
    watchlists::Entity::find().all(database).await
}

pub(super) async fn item_in_watchlist<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    item_id: i64,
) -> Result<Option<WatchlistItem>, DbErr> {
    watchlist_items::Entity::find_by_id(item_id)
        .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
        .one(database)
        .await
}

pub(super) async fn items<C: ConnectionTrait>(
    database: &C,
    id: i64,
    mode: ItemOrderMode,
) -> Result<Vec<WatchlistItem>, DbErr> {
    mode.apply_order(
        watchlist_items::Entity::find().filter(watchlist_items::Column::WatchlistId.eq(id)),
    )
    .all(database)
    .await
}

pub(super) async fn counts_for<C: ConnectionTrait>(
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
        .map(|(watchlist_id, total, watched)| {
            (
                watchlist_id,
                ItemCounts {
                    total_items: total,
                    watched_items: watched,
                },
            )
        })
        .collect())
}

pub(super) async fn item_order_mode<C: ConnectionTrait>(
    database: &C,
    id: i64,
) -> Result<Option<ItemOrderMode>, DbErr> {
    watchlists::Entity::find_by_id(id)
        .select_only()
        .column(watchlists::Column::ItemOrderMode)
        .into_tuple::<ItemOrderMode>()
        .one(database)
        .await
}

pub(super) async fn summary_selections<C: ConnectionTrait>(
    database: &C,
    watchlist_ids: &[i64],
    mode: ItemOrderMode,
) -> Result<HashMap<i64, WatchlistItem>, DbErr> {
    if watchlist_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut window = WindowStatement::partition_by(watchlist_items::Column::WatchlistId);
    window.order_by(watchlist_items::Column::IsWatched, Order::Asc);
    mode.apply_window_order(&mut window);

    let inner = Query::select()
        .column((watchlist_items::Entity, Asterisk))
        .expr_window_as(Func::cust("row_number"), window, Alias::new("cover_rank"))
        .from(watchlist_items::Entity)
        .and_where(
            Expr::col(watchlist_items::Column::WatchlistId).is_in(watchlist_ids.iter().copied()),
        )
        .to_owned();

    let outer = Query::select()
        .column(Asterisk)
        .from_subquery(inner, Alias::new("ranked"))
        .and_where(Expr::col(Alias::new("cover_rank")).eq(1))
        .to_owned();

    database
        .query_all(&outer)
        .await?
        .iter()
        .map(|row| {
            let stored = watchlist_items::Model::from_query_result(row, "")?;
            Ok((stored.watchlist_id, stored))
        })
        .collect()
}
