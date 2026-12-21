use super::storage::{
    bump_revision, immediate, next_rotation_position, read_next_rotation_position, update_watchlists,
};
use super::{FieldPatch, ItemOrderMode, MediaType, WatchlistItem, WatchlistRecord, Watchlists};
use crate::database::entities::{watchlist_items, watchlists};
use crate::features::wrapped::events::{
    EventTimestamp, completed_item_count, record_item_unwatched, record_item_watched, record_watchlist_completed,
    record_watchlist_uncompleted,
};
use sea_orm::{FromQueryResult, QuerySelect, TransactionTrait, prelude::*, sea_query::*};

pub const ITEM_REMOVE_FAILED_MESSAGE: &str = "Failed to remove item";
pub const PARENT_REMOVE_FAILED_MESSAGE: &str = "Failed to remove group";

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

#[derive(Debug)]
pub struct ItemRemoveForm {
    pub action: String,
    pub title: String,
    pub confirm_label: &'static str,
    pub item_title: Option<String>,
    pub description: String,
    pub parent_id: Option<String>,
    pub fallback_error: &'static str,
    pub error: Option<String>,
}

impl ItemRemoveForm {
    pub fn for_item(item: &WatchlistItem) -> Self {
        let labels = RemovalLabels::for_media_type(item.media_type);
        Self {
            action: format!("/watchlists/{}/items/{}/remove", item.watchlist_id, item.id),
            title: format!("{}?", labels.item),
            confirm_label: labels.item,
            item_title: Some(item.title.clone()),
            description: String::new(),
            parent_id: None,
            fallback_error: ITEM_REMOVE_FAILED_MESSAGE,
            error: None,
        }
    }

    pub fn for_parent(
        item: &WatchlistItem,

        parent_id: &str,

        parent_title: &str,

        preview: Option<ParentRemovalPreview>,
    ) -> Self {
        let labels = RemovalLabels::for_media_type(item.media_type);
        let description = match preview {
            Some(preview) => format!(
                "This will remove {} items from {parent_title}, including {} watched.",
                preview.count, preview.watched_count
            ),
            None => {
                format!("This will remove {parent_title} from this watchlist. The affected item count is unavailable.")
            }
        };
        Self {
            action: format!("/watchlists/{}/items/{}/remove-parent", item.watchlist_id, item.id),
            title: format!("{}?", labels.parent),
            confirm_label: labels.parent,
            item_title: None,
            description,
            parent_id: Some(parent_id.to_owned()),
            fallback_error: PARENT_REMOVE_FAILED_MESSAGE,
            error: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemovalLabels {
    pub item: &'static str,
    pub parent: &'static str,
}

impl RemovalLabels {
    pub const fn for_media_type(media_type: MediaType) -> Self {
        match media_type {
            MediaType::Episode => Self { item: "Remove episode", parent: "Remove show" },
            MediaType::Comic => Self { item: "Remove issue", parent: "Remove volume" },
            _ => Self { item: "Remove item", parent: "Remove group" },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, FromQueryResult)]
pub struct ParentRemovalPreview {
    pub count: i64,
    pub watched_count: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemovalResult {
    pub removed_count: u64,
}

impl RemovalResult {
    pub const fn item_message() -> &'static str {
        "Removed item from watchlist."
    }

    pub fn parent_message(self) -> String {
        // v1 always uses plural "items", including 0 and 1.
        format!("Removed {} items from watchlist.", self.removed_count)
    }
}

impl Watchlists {
    pub(crate) async fn write_transaction<T>(
        &self,
        operation: impl AsyncFnOnce(&sea_orm::DatabaseTransaction) -> Result<(T, Option<i64>), DbErr>,
    ) -> Result<T, DbErr> {
        let transaction = self.0.begin_with_options(immediate()).await?;
        let (outcome, bump_id) = operation(&transaction).await?;
        if let Some(watchlist_id) = bump_id {
            bump_revision(&transaction, watchlist_id).await?;
        }
        transaction.commit().await?;
        Ok(outcome)
    }

    pub async fn create_watchlist(&self, input: NewWatchlist) -> Result<WatchlistRecord, DbErr> {
        self.write_transaction(async move |transaction| Ok((create_watchlist_in(transaction, input).await?, None)))
            .await
    }

    pub async fn update_watchlist(&self, changes: WatchlistChanges) -> Result<UpdateOutcome, DbErr> {
        let id = changes.watchlist_id;
        self.write_transaction(async move |transaction| {
            let outcome = update_watchlist_in(transaction, changes).await?;
            Ok((outcome, (outcome == UpdateOutcome::Updated).then_some(id)))
        })
        .await
    }

    pub async fn delete_watchlist(&self, watchlist_id: i64) -> Result<DeleteOutcome, DbErr> {
        delete_watchlist_in(&self.0, watchlist_id).await
    }

    pub async fn set_watched(&self, command: SetWatched) -> Result<SetWatchedOutcome, DbErr> {
        self.set_watched_at(command, EventTimestamp::Now).await
    }

    pub async fn set_watched_at(
        &self,
        command: SetWatched,
        occurred_at: EventTimestamp,
    ) -> Result<SetWatchedOutcome, DbErr> {
        self.write_transaction(async move |transaction| {
            let outcome = set_watched_in_at(transaction, command, occurred_at).await?;
            let bump = match outcome {
                SetWatchedOutcome::Updated { watchlist_id } => Some(watchlist_id),
                _ => None,
            };
            Ok((outcome, bump))
        })
        .await
    }

    /// Leaves watchlist timestamps and `custom_rank` gaps untouched to match v1's SQLite state.
    pub async fn remove_item(&self, watchlist_id: i64, item_id: i64) -> Result<RemovalResult, DbErr> {
        self.delete_and_bump(watchlist_id, watchlist_items::Column::Id.eq(item_id)).await
    }

    pub async fn remove_parent(&self, watchlist_id: i64, parent_id: &str) -> Result<RemovalResult, DbErr> {
        self.delete_and_bump(watchlist_id, watchlist_items::Column::ParentId.eq(parent_id)).await
    }

    async fn delete_and_bump(&self, watchlist_id: i64, filter: SimpleExpr) -> Result<RemovalResult, DbErr> {
        self.write_transaction(async move |transaction| {
            let result = delete_matching(transaction, watchlist_id, filter).await?;
            Ok((result, (result.removed_count > 0).then_some(watchlist_id)))
        })
        .await
    }

    pub async fn parent_removal_preview(
        &self,

        watchlist_id: i64,

        parent_id: &str,
    ) -> Result<Option<ParentRemovalPreview>, DbErr> {
        let watched_case = Expr::case(Expr::col(watchlist_items::Column::IsWatched).eq(true), 1).finally(0);
        let watched_count = Func::coalesce([Expr::from(Func::sum(watched_case)), Expr::val(0)]);
        watchlist_items::Entity::find()
            .select_only()
            .column_as(watchlist_items::Column::Id.count(), "count")
            .expr_as(watched_count, "watched_count")
            .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
            .filter(watchlist_items::Column::ParentId.eq(parent_id))
            .into_model()
            .one(&self.0)
            .await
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
    if super::storage::item_order_mode(transaction, changes.watchlist_id).await?.is_none() {
        return Ok(UpdateOutcome::NotFound);
    }
    if changes.item_order_mode == Some(ItemOrderMode::Custom) {
        backfill_custom_ranks(transaction, changes.watchlist_id).await?;
    }
    let mut update = update_watchlists().filter(Column::Id.eq(changes.watchlist_id));
    if let Some(name) = changes.name {
        update = update.col_expr(Column::Name, Expr::val(name));
    }
    if let Some(value) = changes.description.into_sql_value(|value| (!value.is_empty()).then_some(value)) {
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
    let deleted = watchlists::Entity::delete_by_id(watchlist_id).exec(connection).await?;
    Ok(if deleted.rows_affected > 0 { DeleteOutcome::Deleted } else { DeleteOutcome::NotFound })
}

pub(crate) async fn set_watched_in<C: ConnectionTrait>(
    transaction: &C,
    command: SetWatched,
) -> Result<SetWatchedOutcome, DbErr> {
    set_watched_in_at(transaction, command, EventTimestamp::Now).await
}

pub(crate) async fn set_watched_in_at<C: ConnectionTrait>(
    transaction: &C,
    command: SetWatched,
    occurred_at: EventTimestamp,
) -> Result<SetWatchedOutcome, DbErr> {
    use watchlist_items::{Column, Entity};
    let Some(item) = Entity::find_by_id(command.item_id).one(transaction).await? else {
        return Ok(SetWatchedOutcome::NotFound);
    };
    let watchlist_id = item.watchlist_id;
    if command.expect_watchlist_id.is_some_and(|expected| expected != watchlist_id) {
        return Ok(SetWatchedOutcome::NotFound);
    }
    if item.is_watched == command.is_watched {
        return Ok(SetWatchedOutcome::Unchanged { watchlist_id });
    }
    let watchlist_name = watchlists::Entity::find_by_id(watchlist_id)
        .select_only()
        .column(watchlists::Column::Name)
        .into_tuple::<String>()
        .one(transaction)
        .await?
        .unwrap_or_default();
    let previously_completed =
        if !command.is_watched { completed_item_count(transaction, watchlist_id).await? } else { None };
    Entity::update_many()
        .col_expr(Column::IsWatched, Expr::val(command.is_watched))
        .filter(Column::Id.eq(command.item_id))
        .exec(transaction)
        .await?;
    if command.is_watched {
        if command.update_watchlist_recency {
            update_watchlists()
                .col_expr(watchlists::Column::LastWatchedAt, next_rotation_position())
                .filter(watchlists::Column::Id.eq(watchlist_id))
                .exec(transaction)
                .await?;
        }
        let (_, resolved_occurred) = record_item_watched(transaction, &watchlist_name, &item, occurred_at).await?;
        if let Some(total_items) = completed_item_count(transaction, watchlist_id).await? {
            record_watchlist_completed(transaction, watchlist_id, &watchlist_name, total_items, resolved_occurred)
                .await?;
        }
    } else {
        record_item_unwatched(transaction, &watchlist_name, &item).await?;
        if let Some(total_items) = previously_completed {
            record_watchlist_uncompleted(transaction, watchlist_id, &watchlist_name, total_items).await?;
        }
    }
    Ok(SetWatchedOutcome::Updated { watchlist_id })
}

async fn delete_matching<C: ConnectionTrait>(
    transaction: &C,

    watchlist_id: i64,

    filter: SimpleExpr,
) -> Result<RemovalResult, DbErr> {
    let deleted = watchlist_items::Entity::delete_many()
        .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
        .filter(filter)
        .exec(transaction)
        .await?;
    Ok(RemovalResult { removed_count: deleted.rows_affected })
}

pub(crate) async fn remove_item_in<C: ConnectionTrait>(
    transaction: &C,

    watchlist_id: i64,

    item_id: i64,
) -> Result<RemovalResult, DbErr> {
    delete_matching(transaction, watchlist_id, watchlist_items::Column::Id.eq(item_id)).await
}

pub(crate) async fn remove_parent_in<C: ConnectionTrait>(
    transaction: &C,

    watchlist_id: i64,

    parent_id: &str,
) -> Result<RemovalResult, DbErr> {
    delete_matching(transaction, watchlist_id, watchlist_items::Column::ParentId.eq(parent_id)).await
}

async fn backfill_custom_ranks<C: ConnectionTrait>(transaction: &C, watchlist_id: i64) -> Result<(), DbErr> {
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
        .expr(Func::coalesce([Expr::col(Column::CustomRank).max(), Expr::val(0_i64)]))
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
        .value(Column::CustomRank, Expr::col((Alias::new("release_order"), Alias::new("rank"))).add(max_rank))
        .from(Alias::new("release_order"))
        .and_where(Expr::col((Entity, Column::Id)).equals((Alias::new("release_order"), Column::Id)))
        .to_owned()
        .with(Query::with().cte(cte).to_owned());
    transaction.execute(&update).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removal_labels_and_messages_match_v1() {
        assert_eq!(
            RemovalLabels::for_media_type(MediaType::Episode),
            RemovalLabels { item: "Remove episode", parent: "Remove show" }
        );
        assert_eq!(
            RemovalLabels::for_media_type(MediaType::Comic),
            RemovalLabels { item: "Remove issue", parent: "Remove volume" }
        );
        for media_type in [MediaType::Movie, MediaType::Game, MediaType::Book, MediaType::Anime, MediaType::Manga] {
            assert_eq!(
                RemovalLabels::for_media_type(media_type),
                RemovalLabels { item: "Remove item", parent: "Remove group" }
            );
        }
        assert_eq!(RemovalResult::item_message(), "Removed item from watchlist.");
        for (count, expected) in [
            (0, "Removed 0 items from watchlist."),
            (1, "Removed 1 items from watchlist."),
            (3, "Removed 3 items from watchlist."),
        ] {
            assert_eq!(RemovalResult { removed_count: count }.parent_message(), expected);
        }
    }
}
