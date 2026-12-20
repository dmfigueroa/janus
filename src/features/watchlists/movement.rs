use super::{
    ItemOrderMode, MediaType, WatchlistRecord, Watchlists,
    addition::{DestinationFailure, InsertionIntent, InsertionPosition, validate_addition_destination},
    item_order,
    storage::{bump_revision, immediate, stamp_last_added, watchlist},
};
use crate::database::entities::watchlist_items::{self, Column, Entity};
use sea_orm::{
    ActiveValue::NotSet, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, IntoActiveModel, QueryFilter, QuerySelect,
    Set, TransactionTrait,
};
use std::{borrow::Cow, collections::HashSet};

const TRANSFER_CHUNK_SIZE: usize = 500;

pub enum MoveSource<'a> {
    Item { watchlist_id: Option<i64>, item_id: i64 },
    ParentFromItem { watchlist_id: i64, item_id: i64 },
    Parent { watchlist_id: i64, parent_id: &'a str },
}
pub enum MoveResult {
    Moved { message: String, count: usize },
    Rejected(MoveFailure),
}
pub enum MoveFailure {
    ItemNotFound,
    ParentNotFound,
    Destination(DestinationFailure),
    NoParentGroup,
    SameListAnchor,
    InvalidReference(Option<i64>),
    Duplicate,
    InternalError,
}

impl MoveResult {
    pub fn success(&self) -> bool {
        matches!(self, Self::Moved { .. })
    }
    pub fn code(&self) -> &'static str {
        match self {
            Self::Moved { .. } => "moved",
            Self::Rejected(failure) => match failure {
                MoveFailure::ItemNotFound | MoveFailure::ParentNotFound => "not_found",
                MoveFailure::Destination(destination) => destination.code(),
                MoveFailure::NoParentGroup => "no_parent_group",
                MoveFailure::SameListAnchor | MoveFailure::InvalidReference(_) => "invalid_reference",
                MoveFailure::Duplicate => "duplicate",
                MoveFailure::InternalError => "internal_error",
            },
        }
    }
    pub fn message(&self) -> Cow<'_, str> {
        match self {
            Self::Moved { message, .. } => message.as_str().into(),
            Self::Rejected(failure) => match failure {
                MoveFailure::ItemNotFound => "Item not found.".into(),
                MoveFailure::ParentNotFound => "Parent not found in this watchlist.".into(),
                MoveFailure::Destination(DestinationFailure::NotFound) => "Destination watchlist not found.".into(),
                MoveFailure::Destination(destination) => destination.message().into(),
                MoveFailure::NoParentGroup => "Item has no parent group.".into(),
                MoveFailure::SameListAnchor => "Cannot anchor a move within the same watchlist. Use reorder_watchlist_items for same-list reordering.".into(),
                MoveFailure::InvalidReference(Some(id)) => format!("Reference item {id} is not in this watchlist.").into(),
                MoveFailure::InvalidReference(None) => "Reference item is required for anchored insertion.".into(),
                MoveFailure::Duplicate => "Item already exists in the destination watchlist.".into(),
                MoveFailure::InternalError => "The operation failed unexpectedly. Verify its state before retrying.".into(),
            },
        }
    }
    pub fn affected_count(&self) -> usize {
        match self {
            Self::Moved { count, .. } => *count,
            Self::Rejected(_) => 0,
        }
    }
}

impl Watchlists {
    pub async fn move_items(
        &self,
        source: MoveSource<'_>,
        destination_id: i64,
        insertion: Option<InsertionIntent>,
    ) -> MoveResult {
        match move_in_transaction(self, source, destination_id, insertion).await {
            Ok(outcome) => outcome,
            Err(error) => {
                eprintln!("Watchlist move failed: {error}");
                MoveResult::Rejected(MoveFailure::InternalError)
            }
        }
    }
}

async fn move_in_transaction(
    lists: &Watchlists,
    source: MoveSource<'_>,
    destination_id: i64,
    insertion: Option<InsertionIntent>,
) -> Result<MoveResult, DbErr> {
    let transaction = lists.0.begin_with_options(immediate()).await?;
    let outcome = apply_move(&transaction, source, destination_id, insertion).await;
    if matches!(outcome, Ok(MoveResult::Moved { .. })) {
        transaction.commit().await?;
    }
    outcome
}

async fn apply_move(
    transaction: &sea_orm::DatabaseTransaction,
    source: MoveSource<'_>,
    destination_id: i64,
    insertion: Option<InsertionIntent>,
) -> Result<MoveResult, DbErr> {
    let items = match select_source(transaction, &source).await? {
        Ok(items) => items,
        Err(MoveFailure::NoParentGroup) if watchlist(transaction, destination_id).await?.is_none() => {
            return Ok(MoveResult::Rejected(MoveFailure::Destination(DestinationFailure::NotFound)));
        }
        Err(failure) => return Ok(MoveResult::Rejected(failure)),
    };
    let Some(destination) = watchlist(transaction, destination_id).await? else {
        return Ok(MoveResult::Rejected(MoveFailure::Destination(DestinationFailure::NotFound)));
    };
    if matches!(source, MoveSource::Item { .. })
        && items.first().is_some_and(|item| item.watchlist_id == destination_id)
        && insertion.map(InsertionIntent::position).is_some_and(InsertionPosition::is_anchor)
    {
        return Ok(MoveResult::Rejected(MoveFailure::SameListAnchor));
    }
    if let Err(failure) =
        validate_addition_destination(Some(destination.item_order_mode), insertion.map(InsertionIntent::position))
    {
        return Ok(MoveResult::Rejected(MoveFailure::Destination(failure)));
    }
    if let Err(failure) = move_rows(transaction, &destination, &items, insertion).await? {
        return Ok(MoveResult::Rejected(failure));
    }
    let count = items.len();
    let label = match items.as_slice() {
        [item] => item.title.clone(),
        _ => format!("{count} items"),
    };
    Ok(MoveResult::Moved { message: format!("Moved {label} to {}.", destination.name), count })
}

#[derive(sea_orm::DerivePartialModel)]
#[sea_orm(entity = "watchlist_items::Entity", from_query_result)]
struct DestinationRow {
    id: i64,
    custom_rank: Option<i64>,
    tmdb_id: String,
    media_type: MediaType,
}

async fn select_source(
    transaction: &impl ConnectionTrait,
    source: &MoveSource<'_>,
) -> Result<Result<Vec<watchlist_items::Model>, MoveFailure>, DbErr> {
    let (watchlist_id, item_id) = match *source {
        MoveSource::Item { watchlist_id, item_id } => (watchlist_id, item_id),
        MoveSource::ParentFromItem { watchlist_id, item_id } => (Some(watchlist_id), item_id),
        MoveSource::Parent { watchlist_id, parent_id } => {
            return select_parent(transaction, watchlist_id, parent_id, None).await;
        }
    };
    let mut query = Entity::find_by_id(item_id);
    if let Some(watchlist_id) = watchlist_id {
        query = query.filter(Column::WatchlistId.eq(watchlist_id));
    }
    let Some(item) = query.one(transaction).await? else {
        return Ok(Err(MoveFailure::ItemNotFound));
    };
    if let MoveSource::ParentFromItem { watchlist_id, .. } = *source {
        let Some(parent_id) = item.parent_id.filter(|id| !id.is_empty()) else {
            return Ok(Err(MoveFailure::NoParentGroup));
        };
        return select_parent(transaction, watchlist_id, &parent_id, Some(ItemOrderMode::Custom)).await;
    }
    Ok(Ok(vec![item]))
}

async fn select_parent(
    transaction: &impl ConnectionTrait,
    watchlist_id: i64,
    parent_id: &str,
    order: Option<ItemOrderMode>,
) -> Result<Result<Vec<watchlist_items::Model>, MoveFailure>, DbErr> {
    let mut query = Entity::find().filter(Column::WatchlistId.eq(watchlist_id)).filter(Column::ParentId.eq(parent_id));
    if let Some(mode) = order {
        query = mode.apply_order(query);
    }
    let rows = query.all(transaction).await?;
    Ok(if rows.is_empty() { Err(MoveFailure::ParentNotFound) } else { Ok(rows) })
}

async fn move_rows(
    transaction: &impl ConnectionTrait,
    destination: &WatchlistRecord,
    items: &[watchlist_items::Model],
    insertion: Option<InsertionIntent>,
) -> Result<Result<(), MoveFailure>, DbErr> {
    let first_rank = if destination.item_order_mode == ItemOrderMode::Custom {
        match prepare_custom_insertion(transaction, destination.id, items, insertion).await? {
            Ok(rank) => Some(rank),
            Err(failure) => return Ok(Err(failure)),
        }
    } else if has_destination_duplicate(transaction, destination.id, items).await? {
        return Ok(Err(MoveFailure::Duplicate));
    } else {
        None
    };
    for (chunk_index, chunk) in items.chunks(TRANSFER_CHUNK_SIZE).enumerate() {
        let base_offset = (chunk_index * TRANSFER_CHUNK_SIZE) as i64;
        let inserts = chunk.iter().enumerate().map(|(offset, item)| {
            let mut active = item.clone().into_active_model();
            active.id = NotSet;
            active.watchlist_id = Set(destination.id);
            active.custom_rank = Set(first_rank.map(|rank| rank + base_offset + offset as i64));
            active
        });
        Entity::insert_many(inserts).exec_without_returning(transaction).await?;
        Entity::delete_many().filter(Column::Id.is_in(chunk.iter().map(|item| item.id))).exec(transaction).await?;
    }
    stamp_last_added(transaction, destination.id).await?;
    bump_revision(transaction, destination.id).await?;
    if let Some(source_id) = items.first().map(|item| item.watchlist_id)
        && source_id != destination.id
    {
        bump_revision(transaction, source_id).await?;
    }
    Ok(Ok(()))
}

async fn prepare_custom_insertion(
    transaction: &impl ConnectionTrait,
    destination_id: i64,
    items: &[watchlist_items::Model],
    insertion: Option<InsertionIntent>,
) -> Result<Result<i64, MoveFailure>, DbErr> {
    let existing: Vec<DestinationRow> = ItemOrderMode::Custom
        .apply_order(Entity::find().filter(Column::WatchlistId.eq(destination_id)))
        .into_partial_model()
        .all(transaction)
        .await?;
    let identities: HashSet<_> = existing.iter().map(|row| (row.tmdb_id.as_str(), row.media_type)).collect();
    if items.iter().any(|item| identities.contains(&(item.tmdb_id.as_str(), item.media_type))) {
        return Ok(Err(MoveFailure::Duplicate));
    }
    let index = match insertion.unwrap_or(InsertionIntent::End) {
        InsertionIntent::Beginning => 0,
        InsertionIntent::End => existing.len(),
        intent @ (InsertionIntent::Before(id) | InsertionIntent::After(id)) => {
            let Some(position) = existing.iter().position(|row| row.id == id && row.custom_rank.is_some()) else {
                return Ok(Err(MoveFailure::InvalidReference(Some(id))));
            };
            position + usize::from(matches!(intent, InsertionIntent::After(_)))
        }
    };
    if item_order::is_dense(existing.iter().map(|row| row.custom_rank)) {
        if index < existing.len() && !items.is_empty() {
            item_order::shift(transaction, destination_id, index as i64 + 1, None, items.len() as i64).await?;
        }
    } else {
        let updates: Vec<(i64, i64)> = existing
            .iter()
            .enumerate()
            .filter_map(|(offset, row)| {
                let rank = (offset + 1 + if offset >= index { items.len() } else { 0 }) as i64;
                (row.custom_rank != Some(rank)).then_some((row.id, rank))
            })
            .collect();
        item_order::assign_chunked(transaction, destination_id, &updates).await?;
    }
    Ok(Ok(index as i64 + 1))
}

async fn has_destination_duplicate(
    transaction: &impl ConnectionTrait,
    destination_id: i64,
    items: &[watchlist_items::Model],
) -> Result<bool, DbErr> {
    for chunk in items.chunks(TRANSFER_CHUNK_SIZE) {
        let existing: Vec<(String, MediaType)> = Entity::find()
            .select_only()
            .columns([Column::TmdbId, Column::MediaType])
            .filter(Column::WatchlistId.eq(destination_id))
            .filter(Column::TmdbId.is_in(chunk.iter().map(|item| item.tmdb_id.as_str())))
            .into_tuple()
            .all(transaction)
            .await?;
        let existing_set: HashSet<(&str, MediaType)> =
            existing.iter().map(|(id, media_type)| (id.as_str(), *media_type)).collect();
        if chunk.iter().any(|item| existing_set.contains(&(item.tmdb_id.as_str(), item.media_type))) {
            return Ok(true);
        }
    }
    Ok(false)
}
