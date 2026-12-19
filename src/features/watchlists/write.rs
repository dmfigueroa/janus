//! Shared watchlist metadata writes.
//!
//! Web and MCP validate their own transport values, then call these operations.
//! Inserts and updates preserve v1's lifecycle defaults and Drizzle's
//! application-side `updated_at` timestamp, which SeaORM does not emulate.

use super::storage::{
    bump_revision, immediate, next_rotation_position, read_next_rotation_position,
    update_watchlists,
};
use super::{FieldPatch, ItemOrderMode, WatchlistRecord, Watchlists};
use crate::database::entities::{watchlist_items, watchlists};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, FromQueryResult, QueryFilter, QuerySelect,
    TransactionTrait,
    sea_query::{
        Alias, CommonTableExpression, Expr, ExprTrait, Func, Query, SimpleExpr, WindowStatement,
    },
};

/// A validated new watchlist. Omitted optional values keep v1's insert defaults.
#[derive(Debug)]
pub struct NewWatchlist {
    pub name: String,
    pub description: Option<String>,
    pub item_order_mode: Option<ItemOrderMode>,
}

/// A validated partial update.
#[derive(Debug)]
pub struct WatchlistChanges {
    pub watchlist_id: i64,
    pub name: Option<String>,
    pub description: FieldPatch<String>,
    pub item_order_mode: Option<ItemOrderMode>,
}

/// Expected domain rejection of an update against current stored state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateOutcome {
    Updated,
    NotFound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetWatched {
    pub item_id: i64,
    pub is_watched: bool,
    pub update_watchlist_recency: bool,
    /// `Some` rejects an item that belongs to a different watchlist.
    pub expect_watchlist_id: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetWatchedOutcome {
    Updated { watchlist_id: i64 },
    Unchanged { watchlist_id: i64 },
    NotFound,
}

impl Watchlists {
    /// Inserts one watchlist with v1 creation defaults and returns its stored row.
    ///
    /// # Errors
    /// Returns database failures, including lock contention and failed commits.
    pub async fn create_watchlist(&self, input: NewWatchlist) -> Result<WatchlistRecord, DbErr> {
        let transaction = self.0.begin_with_options(immediate()).await?;
        let record = create_watchlist_in(&transaction, input).await?;
        transaction.commit().await?;
        Ok(record)
    }

    /// Applies a partial update inside one transaction.
    ///
    /// # Errors
    /// Returns database failures, including lock contention and failed commits.
    pub async fn update_watchlist(
        &self,
        changes: WatchlistChanges,
    ) -> Result<UpdateOutcome, DbErr> {
        let transaction = self.0.begin_with_options(immediate()).await?;
        let watchlist_id = changes.watchlist_id;
        let outcome = update_watchlist_in(&transaction, changes).await?;
        if outcome == UpdateOutcome::Updated {
            bump_revision(&transaction, watchlist_id).await?;
            transaction.commit().await?;
        }
        Ok(outcome)
    }

    /// Sets one item's watched flag to an explicit target.
    ///
    /// A rising unwatched-to-watched edge advances `last_watched_at` when
    /// `update_watchlist_recency` is set. An equal target writes nothing.
    ///
    /// # Errors
    ///
    /// Returns database failures, including lock contention and a rejected recency write.
    pub async fn set_watched(&self, command: SetWatched) -> Result<SetWatchedOutcome, DbErr> {
        let transaction = self.0.begin_with_options(immediate()).await?;
        let outcome = set_watched_in(&transaction, command).await?;
        if let SetWatchedOutcome::Updated { watchlist_id } = outcome {
            bump_revision(&transaction, watchlist_id).await?;
            transaction.commit().await?;
        } else {
            transaction.rollback().await?;
        }
        Ok(outcome)
    }
}

pub(crate) async fn create_watchlist_in<C: ConnectionTrait>(
    transaction: &C,
    input: NewWatchlist,
) -> Result<WatchlistRecord, DbErr> {
    let position = read_next_rotation_position(transaction).await?;
    let mut columns = vec![
        watchlists::Column::Name,
        watchlists::Column::Description,
        watchlists::Column::UpdatedAt,
        watchlists::Column::LastWatchedAt,
        watchlists::Column::RotationEntryPosition,
    ];
    let mut exprs: Vec<SimpleExpr> = vec![
        Expr::val(input.name),
        Expr::val(input.description),
        Expr::current_timestamp(),
        Expr::val(position.clone()),
        Expr::val(position),
    ];
    if let Some(mode) = input.item_order_mode {
        columns.push(watchlists::Column::ItemOrderMode);
        exprs.push(Expr::val(mode));
    }
    let mut insert = Query::insert();
    insert
        .into_table(watchlists::Entity)
        .columns(columns)
        .values(exprs)
        .map_err(|error| DbErr::Custom(error.to_string()))?
        .returning_all();
    let row = transaction
        .query_one(&insert)
        .await?
        .ok_or_else(|| DbErr::Custom("Missing created watchlist row".to_owned()))?;
    watchlists::Model::from_query_result(&row, "")
}

pub(crate) async fn update_watchlist_in<C: ConnectionTrait>(
    transaction: &C,
    changes: WatchlistChanges,
) -> Result<UpdateOutcome, DbErr> {
    if super::storage::item_order_mode(transaction, changes.watchlist_id)
        .await?
        .is_none()
    {
        return Ok(UpdateOutcome::NotFound);
    }
    if changes.item_order_mode == Some(ItemOrderMode::Custom) {
        backfill_custom_ranks(transaction, changes.watchlist_id).await?;
    }
    let mut update = update_watchlists().filter(watchlists::Column::Id.eq(changes.watchlist_id));
    if let Some(name) = changes.name {
        update = update.col_expr(watchlists::Column::Name, Expr::val(name));
    }
    if let Some(value) = changes
        .description
        .into_sql_value(|value| (!value.is_empty()).then_some(value))
    {
        update = update.col_expr(watchlists::Column::Description, Expr::val(value));
    }
    if let Some(mode) = changes.item_order_mode {
        update = update.col_expr(watchlists::Column::ItemOrderMode, Expr::val(mode));
    }
    update.exec(transaction).await?;
    Ok(UpdateOutcome::Updated)
}

pub(crate) async fn set_watched_in<C: ConnectionTrait>(
    transaction: &C,
    command: SetWatched,
) -> Result<SetWatchedOutcome, DbErr> {
    let Some((watchlist_id, stored_watched)) = watchlist_items::Entity::find_by_id(command.item_id)
        .select_only()
        .columns([
            watchlist_items::Column::WatchlistId,
            watchlist_items::Column::IsWatched,
        ])
        .into_tuple::<(i64, bool)>()
        .one(transaction)
        .await?
    else {
        return Ok(SetWatchedOutcome::NotFound);
    };
    if command
        .expect_watchlist_id
        .is_some_and(|expected| expected != watchlist_id)
    {
        return Ok(SetWatchedOutcome::NotFound);
    }
    if stored_watched == command.is_watched {
        return Ok(SetWatchedOutcome::Unchanged { watchlist_id });
    }
    watchlist_items::Entity::update_many()
        .col_expr(
            watchlist_items::Column::IsWatched,
            Expr::val(command.is_watched),
        )
        .filter(watchlist_items::Column::Id.eq(command.item_id))
        .exec(transaction)
        .await?;
    if command.is_watched && command.update_watchlist_recency {
        update_watchlists()
            .col_expr(watchlists::Column::LastWatchedAt, next_rotation_position())
            .filter(watchlists::Column::Id.eq(watchlist_id))
            .exec(transaction)
            .await?;
    }
    Ok(SetWatchedOutcome::Updated { watchlist_id })
}

async fn backfill_custom_ranks<C: ConnectionTrait>(
    transaction: &C,
    watchlist_id: i64,
) -> Result<(), DbErr> {
    let has_unranked = watchlist_items::Entity::find()
        .select_only()
        .column(watchlist_items::Column::Id)
        .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
        .filter(watchlist_items::Column::CustomRank.is_null())
        .into_tuple::<i64>()
        .one(transaction)
        .await?
        .is_some();
    if !has_unranked {
        return Ok(());
    }
    let max_rank = watchlist_items::Entity::find()
        .select_only()
        .expr(Func::coalesce([
            Expr::col(watchlist_items::Column::CustomRank).max(),
            Expr::val(0_i64),
        ]))
        .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
        .into_tuple::<i64>()
        .one(transaction)
        .await?
        .unwrap_or(0);
    let mut window = WindowStatement::new();
    ItemOrderMode::Release.apply_window_order(&mut window);
    let cte_select = Query::select()
        .column(watchlist_items::Column::Id)
        .expr_window_as(Func::cust("row_number"), window, Alias::new("rank"))
        .from(watchlist_items::Entity)
        .and_where(Expr::col(watchlist_items::Column::WatchlistId).eq(watchlist_id))
        .and_where(Expr::col(watchlist_items::Column::CustomRank).is_null())
        .to_owned();
    let cte = CommonTableExpression::new()
        .table_name(Alias::new("release_order"))
        .query(cte_select)
        .to_owned();
    let update = Query::update()
        .table(watchlist_items::Entity)
        .value(
            watchlist_items::Column::CustomRank,
            Expr::col((Alias::new("release_order"), Alias::new("rank"))).add(max_rank),
        )
        .from(Alias::new("release_order"))
        .and_where(
            Expr::col((watchlist_items::Entity, watchlist_items::Column::Id))
                .equals((Alias::new("release_order"), watchlist_items::Column::Id)),
        )
        .to_owned()
        .with(Query::with().cte(cte).to_owned());
    transaction.execute(&update).await?;
    Ok(())
}
