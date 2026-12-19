//! SQLite writes for added watchlist items.
//!
//! Callers finish provider HTTP before [`persist_items`]. The write transaction
//! re-reads the destination and does not span a network call.

use crate::database::entities::watchlist_items;
use sea_orm::{
    ActiveValue::NotSet,
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QuerySelect, Set,
    TransactionTrait, TryInsertResult,
    sea_query::{CaseStatement, Expr, ExprTrait},
};

use super::super::storage::{bump_revision, immediate, item_order_mode, stamp_last_added};
use super::super::{ItemOrderMode, MediaType, Watchlists};
use super::destination::{DestinationFailure, validate_addition_destination};
use super::order::{CustomOrderPlan, RankUpdate, StoredOrderItem, plan_custom_order};
use super::request::InsertionIntent;

const INSERT_CHUNK_SIZE: usize = 500;
const RANK_UPDATE_CHUNK_SIZE: usize = 400;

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

pub(super) async fn existing_episode_ids(
    lists: &Watchlists,
    watchlist_id: i64,
    show_id: u64,
) -> Result<std::collections::HashSet<String>, DbErr> {
    let parent_id = format!("tmdb:{show_id}");
    let ids: Vec<String> = watchlist_items::Entity::find()
        .select_only()
        .column(watchlist_items::Column::TmdbId)
        .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
        .filter(watchlist_items::Column::MediaType.eq(MediaType::Episode))
        .filter(watchlist_items::Column::Source.eq("tmdb"))
        .filter(watchlist_items::Column::ParentId.eq(parent_id))
        .into_tuple()
        .all(&lists.0)
        .await?;
    Ok(ids.into_iter().collect())
}

pub(super) async fn movie_exists(
    lists: &Watchlists,
    watchlist_id: i64,
    tmdb_id: &str,
) -> Result<bool, DbErr> {
    media_exists(lists, watchlist_id, tmdb_id, MediaType::Movie).await
}

pub(super) async fn media_exists(
    lists: &Watchlists,
    watchlist_id: i64,
    provider_id: &str,
    media_type: MediaType,
) -> Result<bool, DbErr> {
    let found: Option<i64> = watchlist_items::Entity::find()
        .select_only()
        .column(watchlist_items::Column::Id)
        .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
        .filter(watchlist_items::Column::TmdbId.eq(provider_id))
        .filter(watchlist_items::Column::MediaType.eq(media_type))
        .into_tuple()
        .one(&lists.0)
        .await?;
    Ok(found.is_some())
}

/// Inserts `items` and, when at least one row lands, stamps `last_item_added_at`.
///
/// # Errors
///
/// Returns [`DbErr`] when SQLite rejects the transaction. Destination and
/// reference failures are [`PersistResult`] values with no rows written.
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
    let outcome = write_items(&transaction, watchlist_id, items, insertion).await;
    match outcome {
        Ok(result) => {
            transaction.commit().await?;
            Ok(result)
        }
        Err(error) => {
            let _ = transaction.rollback().await;
            Err(error)
        }
    }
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
    let Some(mode) = mode else {
        return Ok(PersistResult::Destination(DestinationFailure::NotFound));
    };
    let inserted = match mode {
        ItemOrderMode::Custom => {
            let Some(insertion) = insertion else {
                return Ok(PersistResult::Destination(
                    DestinationFailure::InsertionChoiceRequired,
                ));
            };
            insert_custom(transaction, watchlist_id, items, insertion).await?
        }
        ItemOrderMode::Release => insert_release(transaction, watchlist_id, items).await?,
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
        let result = watchlist_items::Entity::insert_many(models)
            .on_conflict_do_nothing_on([
                watchlist_items::Column::WatchlistId,
                watchlist_items::Column::TmdbId,
                watchlist_items::Column::MediaType,
            ])
            .exec_without_returning(transaction)
            .await?;
        if let TryInsertResult::Inserted(count) = result {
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
    let existing = load_custom_items(transaction, watchlist_id).await?;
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
    let plan = plan_custom_order(&existing, &pending, insertion);
    match plan {
        CustomOrderPlan::Unchanged => Ok(PersistResult::Inserted(0)),
        CustomOrderPlan::InvalidReference { reference_item_id } => {
            Ok(PersistResult::InvalidReference { reference_item_id })
        }
        CustomOrderPlan::Writes { inserts, updates } => {
            apply_rank_updates(transaction, watchlist_id, &existing, &updates).await?;
            let mut count = 0u64;
            for chunk in inserts.chunks(INSERT_CHUNK_SIZE) {
                let models = chunk.iter().map(|insert| {
                    prepare_insert(
                        watchlist_id,
                        &items[insert.pending_index],
                        Some(insert.rank),
                    )
                });
                count += watchlist_items::Entity::insert_many(models)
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
        watchlist_items::Entity::update_many()
            .col_expr(
                watchlist_items::Column::CustomRank,
                Expr::col(watchlist_items::Column::CustomRank).add(delta),
            )
            .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
            .filter(watchlist_items::Column::CustomRank.gte(start_rank))
            .exec(transaction)
            .await?;
        return Ok(());
    }
    for chunk in updates.chunks(RANK_UPDATE_CHUNK_SIZE) {
        let rank_case = chunk.iter().fold(CaseStatement::new(), |case, update| {
            case.case(
                Expr::col(watchlist_items::Column::Id).eq(update.id),
                update.rank,
            )
        });
        watchlist_items::Entity::update_many()
            .col_expr(watchlist_items::Column::CustomRank, rank_case.into())
            .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
            .filter(watchlist_items::Column::Id.is_in(chunk.iter().map(|update| update.id)))
            .exec(transaction)
            .await?;
    }
    Ok(())
}

fn contiguous_suffix_shift(
    existing: &[StoredOrderItem],
    updates: &[RankUpdate],
) -> Option<(i64, i64)> {
    let dense = existing
        .iter()
        .enumerate()
        .all(|(index, item)| item.custom_rank == Some(index as i64 + 1));
    if !dense {
        return None;
    }
    let first_old = updates.first()?.old_rank?;
    let delta = updates.first()?.rank - first_old;
    if delta <= 0 {
        return None;
    }
    let expected_len = existing.len().checked_sub(first_old as usize - 1)?;
    if updates.len() != expected_len {
        return None;
    }
    let uniform = updates.iter().enumerate().all(|(offset, update)| {
        let expected_old = first_old + offset as i64;
        update.old_rank == Some(expected_old) && update.rank == expected_old + delta
    });
    uniform.then_some((first_old, delta))
}

async fn load_custom_items(
    transaction: &impl ConnectionTrait,
    watchlist_id: i64,
) -> Result<Vec<StoredOrderItem>, DbErr> {
    ItemOrderMode::Custom
        .apply_order(
            watchlist_items::Entity::find()
                .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id)),
        )
        .into_partial_model()
        .all(transaction)
        .await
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
