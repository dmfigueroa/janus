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

#[derive(Debug)]
pub struct NewWatchlist {
    pub name: String,
    pub description: Option<String>,
    pub item_order_mode: Option<ItemOrderMode>,
}

#[derive(Debug)]
pub struct WatchlistChanges {
    pub watchlist_id: i64,
    pub name: Option<String>,
    pub description: FieldPatch<String>,
    pub item_order_mode: Option<ItemOrderMode>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateOutcome {
    Updated,
    NotFound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteOutcome {
    Deleted,
    NotFound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetWatched {
    pub item_id: i64,
    pub is_watched: bool,
    pub update_watchlist_recency: bool,
    pub expect_watchlist_id: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetWatchedOutcome {
    Updated { watchlist_id: i64 },
    Unchanged { watchlist_id: i64 },
    NotFound,
}

impl Watchlists {
    pub async fn create_watchlist(&self, input: NewWatchlist) -> Result<WatchlistRecord, DbErr> {
        let transaction = self.0.begin_with_options(immediate()).await?;
        let record = create_watchlist_in(&transaction, input).await?;
        transaction.commit().await?;
        Ok(record)
    }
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
    pub async fn delete_watchlist(&self, watchlist_id: i64) -> Result<DeleteOutcome, DbErr> {
        delete_watchlist_in(&self.0, watchlist_id).await
    }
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
    use watchlists::Column;
    let position = read_next_rotation_position(transaction).await?;
    let mut columns = vec![
        Column::Name,
        Column::Description,
        Column::UpdatedAt,
        Column::LastWatchedAt,
        Column::RotationEntryPosition,
    ];
    let mut exprs: Vec<SimpleExpr> = vec![
        Expr::val(input.name),
        Expr::val(input.description),
        Expr::current_timestamp(),
        Expr::val(position.clone()),
        Expr::val(position),
    ];
    if let Some(mode) = input.item_order_mode {
        columns.push(Column::ItemOrderMode);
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
    use watchlists::Column;
    if super::storage::item_order_mode(transaction, changes.watchlist_id)
        .await?
        .is_none()
    {
        return Ok(UpdateOutcome::NotFound);
    }
    if changes.item_order_mode == Some(ItemOrderMode::Custom) {
        backfill_custom_ranks(transaction, changes.watchlist_id).await?;
    }
    let mut update = update_watchlists().filter(Column::Id.eq(changes.watchlist_id));
    if let Some(name) = changes.name {
        update = update.col_expr(Column::Name, Expr::val(name));
    }
    if let Some(value) = changes
        .description
        .into_sql_value(|v| (!v.is_empty()).then_some(v))
    {
        update = update.col_expr(Column::Description, Expr::val(value));
    }
    if let Some(mode) = changes.item_order_mode {
        update = update.col_expr(Column::ItemOrderMode, Expr::val(mode));
    }
    update.exec(transaction).await?;
    Ok(UpdateOutcome::Updated)
}

pub(crate) async fn delete_watchlist_in<C: ConnectionTrait>(
    connection: &C,
    watchlist_id: i64,
) -> Result<DeleteOutcome, DbErr> {
    let deleted = watchlists::Entity::delete_by_id(watchlist_id)
        .exec(connection)
        .await?;
    Ok(if deleted.rows_affected > 0 {
        DeleteOutcome::Deleted
    } else {
        DeleteOutcome::NotFound
    })
}

pub(crate) async fn set_watched_in<C: ConnectionTrait>(
    transaction: &C,
    command: SetWatched,
) -> Result<SetWatchedOutcome, DbErr> {
    use watchlist_items::{Column, Entity};
    let Some((watchlist_id, stored_watched)) = Entity::find_by_id(command.item_id)
        .select_only()
        .columns([Column::WatchlistId, Column::IsWatched])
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
    Entity::update_many()
        .col_expr(Column::IsWatched, Expr::val(command.is_watched))
        .filter(Column::Id.eq(command.item_id))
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
    use watchlist_items::{Column, Entity};
    let has_unranked = Entity::find()
        .select_only()
        .column(Column::Id)
        .filter(Column::WatchlistId.eq(watchlist_id))
        .filter(Column::CustomRank.is_null())
        .into_tuple::<i64>()
        .one(transaction)
        .await?
        .is_some();
    if !has_unranked {
        return Ok(());
    }
    let max_rank = Entity::find()
        .select_only()
        .expr(Func::coalesce([
            Expr::col(Column::CustomRank).max(),
            Expr::val(0_i64),
        ]))
        .filter(Column::WatchlistId.eq(watchlist_id))
        .into_tuple::<i64>()
        .one(transaction)
        .await?
        .unwrap_or(0);
    let mut window = WindowStatement::new();
    ItemOrderMode::Release.apply_window_order(&mut window);
    let cte = CommonTableExpression::new()
        .table_name(Alias::new("release_order"))
        .query(
            Query::select()
                .column(Column::Id)
                .expr_window_as(Func::cust("row_number"), window, Alias::new("rank"))
                .from(Entity)
                .and_where(Expr::col(Column::WatchlistId).eq(watchlist_id))
                .and_where(Expr::col(Column::CustomRank).is_null())
                .to_owned(),
        )
        .to_owned();
    let update = Query::update()
        .table(Entity)
        .value(
            Column::CustomRank,
            Expr::col((Alias::new("release_order"), Alias::new("rank"))).add(max_rank),
        )
        .from(Alias::new("release_order"))
        .and_where(
            Expr::col((Entity, Column::Id)).equals((Alias::new("release_order"), Column::Id)),
        )
        .to_owned()
        .with(Query::with().cte(cte).to_owned());
    transaction.execute(&update).await?;
    Ok(())
}
