//! SQLite writes for added watchlist items.
//!
//! Callers finish provider HTTP before [`persist_items`]. The write transaction
//! re-reads the destination and does not span a network call.

use crate::database::entities::watchlist_items;
use sea_orm::{
    ActiveValue::NotSet, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter,
    QuerySelect, Set, TransactionTrait, TryInsertResult, sea_query::Expr,
};

use super::super::storage::{item_order_mode, stamp_last_added};
use super::super::{ItemOrderMode, MediaType, Watchlists};
use super::destination::{DestinationFailure, InsertionPosition, validate_addition_destination};
use super::order::{CustomOrderPlan, PendingInsert, StoredOrderItem, plan_custom_order};
use super::request::InsertionIntent;

pub(super) struct NewItem {
    pub(super) tmdb_id: String,
    pub(super) source: &'static str,
    pub(super) media_type: MediaType,
    pub(super) title: String,
    pub(super) parent_id: Option<String>,
    pub(super) parent_title: Option<String>,
    pub(super) season: Option<i64>,
    pub(super) episode: Option<String>,
    pub(super) poster_path: Option<String>,
    pub(super) release_date: Option<String>,
    pub(super) vote_average: Option<f64>,
    pub(super) runtime: i64,
    pub(super) authors: Option<Vec<String>>,
}

pub(super) enum PersistResult {
    Inserted(u32),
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
        .filter(watchlist_items::Column::MediaType.eq("episode"))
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
        .filter(watchlist_items::Column::MediaType.eq(media_type.as_str()))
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
    items: &[NewItem],
    insertion: &InsertionIntent,
) -> Result<PersistResult, DbErr> {
    if items.is_empty() {
        return Ok(PersistResult::Inserted(0));
    }
    let transaction = lists.0.begin().await?;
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
    items: &[NewItem],
    insertion: &InsertionIntent,
) -> Result<PersistResult, DbErr> {
    let mode = item_order_mode(transaction, watchlist_id).await?;
    if let Err(failure) = validate_addition_destination(mode, insertion.position) {
        return Ok(PersistResult::Destination(failure));
    }
    let Some(mode) = mode else {
        return Ok(PersistResult::Destination(DestinationFailure::NotFound));
    };
    let inserted = match mode {
        ItemOrderMode::Custom => {
            let Some(position) = insertion.position else {
                return Ok(PersistResult::Destination(
                    DestinationFailure::InsertionChoiceRequired,
                ));
            };
            insert_custom(
                transaction,
                watchlist_id,
                items,
                position,
                insertion.reference_item_id,
            )
            .await?
        }
        ItemOrderMode::Release => insert_release(transaction, watchlist_id, items).await?,
    };
    if let PersistResult::Inserted(count) = inserted
        && count > 0
    {
        stamp_last_added(transaction, watchlist_id).await?;
    }
    Ok(inserted)
}

async fn insert_release(
    transaction: &impl ConnectionTrait,
    watchlist_id: i64,
    items: &[NewItem],
) -> Result<PersistResult, DbErr> {
    let mut inserted = 0u32;
    for item in items {
        let result = watchlist_items::Entity::insert(new_item_model(watchlist_id, item, None))
            .on_conflict_do_nothing_on([
                watchlist_items::Column::WatchlistId,
                watchlist_items::Column::TmdbId,
                watchlist_items::Column::MediaType,
            ])
            .exec_without_returning(transaction)
            .await?;
        if let TryInsertResult::Inserted(count) = result {
            inserted += count as u32;
        }
    }
    Ok(PersistResult::Inserted(inserted))
}

async fn insert_custom(
    transaction: &impl ConnectionTrait,
    watchlist_id: i64,
    items: &[NewItem],
    position: InsertionPosition,
    reference_item_id: Option<i64>,
) -> Result<PersistResult, DbErr> {
    let existing = load_custom_items(transaction, watchlist_id).await?;
    let pending: Vec<PendingInsert> = items
        .iter()
        .map(|item| PendingInsert {
            tmdb_id: item.tmdb_id.clone(),
            media_type: item.media_type,
            release_date: item.release_date.clone(),
        })
        .collect();
    let plan = plan_custom_order(&existing, &pending, position, reference_item_id);
    match plan {
        CustomOrderPlan::Unchanged => Ok(PersistResult::Inserted(0)),
        CustomOrderPlan::InvalidReference { reference_item_id } => {
            Ok(PersistResult::InvalidReference { reference_item_id })
        }
        CustomOrderPlan::Writes { inserts, updates } => {
            let count = inserts.len() as u32;
            for insert in inserts {
                let item = &items[insert.pending_index];
                watchlist_items::Entity::insert(new_item_model(
                    watchlist_id,
                    item,
                    Some(insert.rank),
                ))
                .exec_without_returning(transaction)
                .await?;
            }
            for update in updates {
                watchlist_items::Entity::update_many()
                    .col_expr(watchlist_items::Column::CustomRank, Expr::val(update.rank))
                    .filter(watchlist_items::Column::Id.eq(update.id))
                    .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
                    .exec(transaction)
                    .await?;
            }
            Ok(PersistResult::Inserted(count))
        }
    }
}

async fn load_custom_items(
    transaction: &impl ConnectionTrait,
    watchlist_id: i64,
) -> Result<Vec<StoredOrderItem>, DbErr> {
    type CustomOrderRow = (i64, String, String, Option<String>, Option<i64>);
    let rows: Vec<CustomOrderRow> = ItemOrderMode::Custom
        .apply_order(
            watchlist_items::Entity::find()
                .select_only()
                .columns([
                    watchlist_items::Column::Id,
                    watchlist_items::Column::TmdbId,
                    watchlist_items::Column::MediaType,
                    watchlist_items::Column::ReleaseDate,
                    watchlist_items::Column::CustomRank,
                ])
                .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id)),
        )
        .into_tuple()
        .all(transaction)
        .await?;
    rows.into_iter()
        .map(
            |(id, tmdb_id, media_type, release_date, custom_rank)| -> Result<_, DbErr> {
                Ok(StoredOrderItem {
                    id,
                    tmdb_id,
                    media_type: MediaType::from_stored(&media_type)?,
                    release_date,
                    custom_rank,
                })
            },
        )
        .collect()
}

fn new_item_model(
    watchlist_id: i64,
    item: &NewItem,
    custom_rank: Option<i64>,
) -> watchlist_items::ActiveModel {
    watchlist_items::ActiveModel {
        id: NotSet,
        watchlist_id: Set(watchlist_id),
        tmdb_id: Set(item.tmdb_id.clone()),
        source: Set(item.source.to_owned()),
        media_type: Set(item.media_type.as_str().to_owned()),
        title: Set(item.title.clone()),
        parent_id: Set(item.parent_id.clone()),
        parent_title: Set(item.parent_title.clone()),
        season: Set(item.season),
        episode: Set(item.episode.clone()),
        poster_path: Set(item.poster_path.clone()),
        release_date: Set(item.release_date.clone()),
        vote_average: Set(item.vote_average),
        runtime: Set(Some(item.runtime)),
        custom_rank: Set(custom_rank),
        is_watched: Set(false),
        authors: Set(authors_json(&item.authors)),
        added_at: NotSet,
    }
}

fn authors_json(authors: &Option<Vec<String>>) -> Option<String> {
    authors
        .as_ref()
        .map(|values| serde_json::to_string(values).unwrap_or_else(|_| "[]".to_owned()))
}
