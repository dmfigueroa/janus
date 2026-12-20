use super::super::item_order;
use super::super::storage::{bump_revision, immediate, item_order_mode, stamp_last_added};
use super::super::{ItemOrderMode, MediaType, Watchlists};
use super::order::{CustomOrderPlan, RankUpdate, StoredOrderItem, plan_custom_order};
use super::{DestinationFailure, InsertionIntent, validate_addition_destination};
use crate::database::entities::watchlist_items::{self, Column, Entity};
use sea_orm::{
    ActiveValue::NotSet, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter,
    QuerySelect, Set, TransactionTrait, TryInsertResult,
};
use std::collections::HashSet;

const INSERT_CHUNK_SIZE: usize = 500;

pub(super) enum PersistResult {
    Inserted(u64),
    Destination(DestinationFailure),
    InvalidReference { reference_item_id: Option<i64> },
}

pub(super) fn invalid_reference_message(reference_item_id: Option<i64>) -> String {
    match reference_item_id {
        Some(id) => format!("Reference item {id} is not in this watchlist."),
        None => "Reference item is required for anchored insertion.".into(),
    }
}

pub(super) async fn order_mode(
    lists: &Watchlists,
    watchlist_id: i64,
) -> Result<Option<ItemOrderMode>, DbErr> {
    item_order_mode(&lists.0, watchlist_id).await
}

pub(super) async fn existing_parent_item_ids(
    lists: &Watchlists,
    watchlist_id: i64,
    media_type: MediaType,
    source: &str,
    parent_id: &str,
) -> Result<HashSet<String>, DbErr> {
    let ids: Vec<String> = Entity::find()
        .select_only()
        .column(Column::TmdbId)
        .filter(Column::WatchlistId.eq(watchlist_id))
        .filter(Column::MediaType.eq(media_type))
        .filter(Column::Source.eq(source))
        .filter(Column::ParentId.eq(parent_id))
        .into_tuple()
        .all(&lists.0)
        .await?;
    Ok(ids.into_iter().collect())
}

pub(super) async fn media_exists(
    lists: &Watchlists,
    watchlist_id: i64,
    provider_id: &str,
    media_type: MediaType,
) -> Result<bool, DbErr> {
    Ok(Entity::find()
        .select_only()
        .column(Column::Id)
        .filter(Column::WatchlistId.eq(watchlist_id))
        .filter(Column::TmdbId.eq(provider_id))
        .filter(Column::MediaType.eq(media_type))
        .into_tuple::<i64>()
        .one(&lists.0)
        .await?
        .is_some())
}

pub(super) async fn persist_items(
    lists: &Watchlists,
    watchlist_id: i64,
    items: &[watchlist_items::ActiveModel],
    insertion: Option<InsertionIntent>,
) -> Result<PersistResult, DbErr> {
    if items.is_empty() {
        return Ok(PersistResult::Inserted(0));
    }
    let transaction = lists.0.begin_with_options(immediate()).await?;
    let result = write_items(&transaction, watchlist_id, items, insertion).await?;
    transaction.commit().await?;
    Ok(result)
}

async fn write_items(
    transaction: &impl ConnectionTrait,
    watchlist_id: i64,
    items: &[watchlist_items::ActiveModel],
    insertion: Option<InsertionIntent>,
) -> Result<PersistResult, DbErr> {
    let mode = item_order_mode(transaction, watchlist_id).await?;
    if let Err(failure) =
        validate_addition_destination(mode, insertion.map(InsertionIntent::position))
    {
        return Ok(PersistResult::Destination(failure));
    }
    let inserted = match mode {
        None => return Ok(PersistResult::Destination(DestinationFailure::NotFound)),
        Some(ItemOrderMode::Custom) => match insertion {
            Some(insertion) => insert_custom(transaction, watchlist_id, items, insertion).await?,
            None => {
                return Ok(PersistResult::Destination(
                    DestinationFailure::InsertionChoiceRequired,
                ));
            }
        },
        Some(ItemOrderMode::Release) => insert_release(transaction, watchlist_id, items).await?,
    };
    if let PersistResult::Inserted(count) = inserted
        && count > 0
    {
        stamp_last_added(transaction, watchlist_id).await?;
        bump_revision(transaction, watchlist_id).await?;
    }
    Ok(inserted)
}

async fn insert_release(
    transaction: &impl ConnectionTrait,
    watchlist_id: i64,
    items: &[watchlist_items::ActiveModel],
) -> Result<PersistResult, DbErr> {
    let mut inserted = 0u64;
    for chunk in items.chunks(INSERT_CHUNK_SIZE) {
        let models = chunk
            .iter()
            .map(|item| prepare_insert(watchlist_id, item, None));
        if let TryInsertResult::Inserted(count) = Entity::insert_many(models)
            .on_conflict_do_nothing_on([Column::WatchlistId, Column::TmdbId, Column::MediaType])
            .exec_without_returning(transaction)
            .await?
        {
            inserted += count;
        }
    }
    Ok(PersistResult::Inserted(inserted))
}

async fn insert_custom(
    transaction: &impl ConnectionTrait,
    watchlist_id: i64,
    items: &[watchlist_items::ActiveModel],
    insertion: InsertionIntent,
) -> Result<PersistResult, DbErr> {
    let existing: Vec<StoredOrderItem> = ItemOrderMode::Custom
        .apply_order(Entity::find().filter(Column::WatchlistId.eq(watchlist_id)))
        .into_partial_model()
        .all(transaction)
        .await?;
    let pending: Vec<_> = items
        .iter()
        .map(|item| {
            (
                item.tmdb_id.as_ref().as_str(),
                *item.media_type.as_ref(),
                item.release_date.as_ref().as_deref(),
            )
        })
        .collect();
    match plan_custom_order(&existing, &pending, insertion) {
        CustomOrderPlan::Unchanged => Ok(PersistResult::Inserted(0)),
        CustomOrderPlan::InvalidReference { reference_item_id } => {
            Ok(PersistResult::InvalidReference { reference_item_id })
        }
        CustomOrderPlan::Writes { inserts, updates } => {
            apply_rank_updates(transaction, watchlist_id, &existing, &updates).await?;
            let mut count = 0u64;
            for chunk in inserts.chunks(INSERT_CHUNK_SIZE) {
                let models = chunk.iter().map(|ins| {
                    prepare_insert(watchlist_id, &items[ins.pending_index], Some(ins.rank))
                });
                count += Entity::insert_many(models)
                    .exec_without_returning(transaction)
                    .await?;
            }
            Ok(PersistResult::Inserted(count))
        }
    }
}

async fn apply_rank_updates(
    transaction: &impl ConnectionTrait,
    watchlist_id: i64,
    existing: &[StoredOrderItem],
    updates: &[RankUpdate],
) -> Result<(), DbErr> {
    if updates.is_empty() {
        return Ok(());
    }
    if let Some((start_rank, delta)) = contiguous_suffix_shift(existing, updates) {
        return item_order::shift(transaction, watchlist_id, start_rank, None, delta).await;
    }
    let pairs: Vec<(i64, i64)> = updates.iter().map(|u| (u.id, u.rank)).collect();
    item_order::assign_chunked(transaction, watchlist_id, &pairs).await
}

fn contiguous_suffix_shift(
    existing: &[StoredOrderItem],
    updates: &[RankUpdate],
) -> Option<(i64, i64)> {
    if !item_order::is_dense(existing.iter().map(|item| item.custom_rank)) {
        return None;
    }
    let first_old = updates.first()?.old_rank?;
    let delta = updates.first()?.rank - first_old;
    if delta <= 0 || updates.len() != existing.len().checked_sub(first_old as usize - 1)? {
        return None;
    }
    updates
        .iter()
        .enumerate()
        .all(|(offset, u)| {
            u.old_rank == Some(first_old + offset as i64)
                && u.rank == first_old + offset as i64 + delta
        })
        .then_some((first_old, delta))
}

fn prepare_insert(
    watchlist_id: i64,
    item: &watchlist_items::ActiveModel,
    custom_rank: Option<i64>,
) -> watchlist_items::ActiveModel {
    let mut item = item.clone();
    item.id = NotSet;
    item.watchlist_id = Set(watchlist_id);
    item.custom_rank = Set(custom_rank);
    item.is_watched = Set(false);
    item.added_at = NotSet;
    item
}
