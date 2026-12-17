use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, FromQueryResult, Order, QueryFilter,
    QuerySelect, SqliteTransactionMode, TransactionOptions, UpdateMany,
    sea_query::{
        Alias, Asterisk, Expr, ExprTrait, Func, OnConflict, Query, SimpleExpr, SubQueryStatement,
        WindowStatement,
    },
};
use std::collections::HashMap;

use crate::database::entities::{watchlist_items, watchlist_revisions, watchlists};

use super::ItemOrderMode;
use super::snapshot::{WatchlistItem, WatchlistRecord};

pub(crate) async fn bump_revision<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
) -> Result<(), DbErr> {
    let mut insert = Query::insert();
    insert
        .into_table(watchlist_revisions::Entity)
        .columns([
            watchlist_revisions::Column::WatchlistId,
            watchlist_revisions::Column::Revision,
        ])
        .values([Expr::val(watchlist_id), Expr::val(1_i64)])
        .map_err(|error| DbErr::Custom(error.to_string()))?
        .on_conflict(
            OnConflict::column(watchlist_revisions::Column::WatchlistId)
                .value(
                    watchlist_revisions::Column::Revision,
                    Expr::col(watchlist_revisions::Column::Revision).add(1_i64),
                )
                .to_owned(),
        );
    database.execute(&insert).await?;
    Ok(())
}

pub(super) async fn revision<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
) -> Result<i64, DbErr> {
    Ok(watchlist_revisions::Entity::find_by_id(watchlist_id)
        .select_only()
        .column(watchlist_revisions::Column::Revision)
        .into_tuple::<i64>()
        .one(database)
        .await?
        .unwrap_or(0))
}

#[derive(Clone, Copy, Default)]
pub(crate) struct ItemCounts {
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

fn monotonic_stamp(column_expr: SimpleExpr) -> SimpleExpr {
    let latest = Query::select()
        .expr(Func::max(Func::cust("julianday").arg(column_expr)))
        .from(watchlists::Entity)
        .to_owned();
    let next_slot = SimpleExpr::from(Func::coalesce([
        SimpleExpr::SubQuery(None, Box::new(SubQueryStatement::SelectStatement(latest))),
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

// v1 binds new watchlists to the back of the global rotation with the same
// millisecond-monotonic timestamp expression used for watched/skipped lists.
pub(super) fn next_rotation_position() -> SimpleExpr {
    monotonic_stamp(Expr::col(watchlists::Column::LastWatchedAt))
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

pub(super) async fn stamp_last_added(
    transaction: &impl ConnectionTrait,
    watchlist_id: i64,
) -> Result<(), DbErr> {
    let next_stamp = monotonic_stamp(
        Func::coalesce([
            Expr::col(watchlists::Column::LastItemAddedAt),
            Expr::col(watchlists::Column::CreatedAt),
        ])
        .into(),
    );
    update_watchlists()
        .col_expr(watchlists::Column::LastItemAddedAt, next_stamp)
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

pub(super) async fn watchlists_by_ids<C: ConnectionTrait>(
    database: &C,
    ids: &[i64],
) -> Result<Vec<WatchlistRecord>, DbErr> {
    let requested = watchlists::Column::Id.is_in(ids.iter().copied());
    let query = watchlists::Entity::find().filter(requested);
    query.all(database).await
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
    limit: Option<u64>,
) -> Result<Vec<WatchlistItem>, DbErr> {
    apply_text_filter(id, mode, "")
        .limit(limit)
        .all(database)
        .await
}

pub(super) async fn items_by_ids<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    item_ids: &[i64],
) -> Result<Vec<WatchlistItem>, DbErr> {
    if item_ids.is_empty() {
        return Ok(Vec::new());
    }
    watchlist_items::Entity::find()
        .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
        .filter(watchlist_items::Column::Id.is_in(item_ids.iter().copied()))
        .all(database)
        .await
}

pub(super) async fn default_focused_item<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    mode: ItemOrderMode,
    normalized_query: &str,
    unwatched_only: bool,
) -> Result<Option<WatchlistItem>, DbErr> {
    let matching = || apply_text_filter(watchlist_id, mode, normalized_query);
    let unwatched = matching()
        .filter(watchlist_items::Column::IsWatched.eq(false))
        .one(database)
        .await?;
    if unwatched.is_some() || unwatched_only {
        return Ok(unwatched);
    }
    matching().one(database).await
}

#[derive(Clone, Debug, PartialEq, Eq, FromQueryResult)]
pub(super) struct ItemStub {
    pub id: i64,
    pub is_watched: bool,
    pub release_date: Option<String>,
}

pub(super) async fn item_stubs<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    mode: ItemOrderMode,
    normalized_query: &str,
) -> Result<Vec<ItemStub>, DbErr> {
    use watchlist_items::Column;
    apply_text_filter(watchlist_id, mode, normalized_query)
        .select_only()
        .columns([Column::Id, Column::IsWatched, Column::ReleaseDate])
        .into_model::<ItemStub>()
        .all(database)
        .await
}

fn apply_text_filter(
    watchlist_id: i64,
    mode: ItemOrderMode,
    normalized_query: &str,
) -> sea_orm::Select<watchlist_items::Entity> {
    use watchlist_items::Column;
    let mut query = watchlist_items::Entity::find().filter(Column::WatchlistId.eq(watchlist_id));
    if !normalized_query.is_empty() {
        let has = |column: Column| {
            Expr::expr(
                Func::cust("instr")
                    .arg(Func::lower(Expr::col(column)))
                    .arg(normalized_query),
            )
            .gt(0)
        };
        query = query.filter(
            has(Column::Title)
                .or(has(Column::ParentTitle))
                .or(has(Column::Episode)),
        );
    }
    mode.apply_order(query)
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
