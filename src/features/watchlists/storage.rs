use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, FromQueryResult, QueryFilter, QuerySelect,
    SqliteTransactionMode, TransactionOptions, UpdateMany,
    sea_query::{
        Expr, ExprTrait, Func, OnConflict, Query, SelectStatement, SimpleExpr, SubQueryStatement,
    },
};

use crate::database::entities::{watchlist_items, watchlist_revisions, watchlists};

use super::ItemOrderMode;
use super::snapshot::{WatchlistItem, WatchlistRecord};
pub(super) use super::summary_queries::{
    counts_for, has_unwatched_item, total_counts_all, total_counts_for,
};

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
    pub title: String,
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
        .columns([
            Column::Id,
            Column::Title,
            Column::IsWatched,
            Column::ReleaseDate,
        ])
        .into_model::<ItemStub>()
        .all(database)
        .await
}

pub(crate) fn has_unwatched_subquery() -> SelectStatement {
    Query::select()
        .expr(Expr::val(1))
        .from(watchlist_items::Entity)
        .and_where(
            Expr::col((
                watchlist_items::Entity,
                watchlist_items::Column::WatchlistId,
            ))
            .equals((watchlists::Entity, watchlists::Column::Id)),
        )
        .and_where(
            Expr::col((watchlist_items::Entity, watchlist_items::Column::IsWatched)).eq(false),
        )
        .to_owned()
}

pub(super) fn text_match_expr(normalized_query: &str) -> SimpleExpr {
    use watchlist_items::Column;
    let has = |column: Column| {
        Expr::expr(
            Func::cust("instr")
                .arg(Func::lower(Expr::col(column)))
                .arg(normalized_query),
        )
        .gt(0)
    };
    has(Column::Title)
        .or(has(Column::ParentTitle))
        .or(has(Column::Episode))
}

pub(super) fn apply_text_filter(
    watchlist_id: i64,
    mode: ItemOrderMode,
    normalized_query: &str,
) -> sea_orm::Select<watchlist_items::Entity> {
    let mut query = watchlist_items::Entity::find()
        .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id));
    if !normalized_query.is_empty() {
        query = query.filter(text_match_expr(normalized_query));
    }
    mode.apply_order(query)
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
