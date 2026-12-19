use std::collections::HashSet;

use crate::database::entities::watchlist_items;
use sea_orm::{
    ActiveValue::NotSet,
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, IntoActiveModel, QueryFilter, QuerySelect,
    Set,
    sea_query::{CaseStatement, Expr, ExprTrait},
};

use super::{MoveFailure, MoveSource};
use crate::features::watchlists::{
    ItemOrderMode, MediaType, WatchlistRecord,
    addition::InsertionIntent,
    storage::{bump_revision, stamp_last_added},
};

pub(super) async fn select_source(
    transaction: &impl ConnectionTrait,
    source: &MoveSource<'_>,
) -> Result<Result<Vec<watchlist_items::Model>, MoveFailure>, DbErr> {
    let (watchlist_id, item_id) = match *source {
        MoveSource::Item {
            watchlist_id,
            item_id,
        } => (watchlist_id, item_id),
        MoveSource::ParentFromItem {
            watchlist_id,
            item_id,
        } => (Some(watchlist_id), item_id),
        MoveSource::Parent {
            watchlist_id,
            parent_id,
        } => {
            // V1 only sorts siblings when the selection starts from a web item.
            return select_parent(transaction, watchlist_id, parent_id, None).await;
        }
    };
    let mut query = watchlist_items::Entity::find_by_id(item_id);
    if let Some(watchlist_id) = watchlist_id {
        query = query.filter(watchlist_items::Column::WatchlistId.eq(watchlist_id));
    }
    let Some(item) = query.one(transaction).await? else {
        return Ok(Err(MoveFailure::ItemNotFound));
    };
    if let MoveSource::ParentFromItem { watchlist_id, .. } = *source {
        let Some(parent_id) = item.parent_id.filter(|id| !id.is_empty()) else {
            return Ok(Err(MoveFailure::NoParentGroup));
        };
        return select_parent(
            transaction,
            watchlist_id,
            &parent_id,
            Some(ItemOrderMode::Custom),
        )
        .await;
    }
    Ok(Ok(vec![item]))
}

async fn select_parent(
    transaction: &impl ConnectionTrait,
    watchlist_id: i64,
    parent_id: &str,
    order: Option<ItemOrderMode>,
) -> Result<Result<Vec<watchlist_items::Model>, MoveFailure>, DbErr> {
    let query = watchlist_items::Entity::find()
        .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
        .filter(watchlist_items::Column::ParentId.eq(parent_id));
    let query = match order {
        Some(mode) => mode.apply_order(query),
        None => query,
    };
    let rows = query.all(transaction).await?;
    if rows.is_empty() {
        return Ok(Err(MoveFailure::ParentNotFound));
    }
    Ok(Ok(rows))
}

#[derive(sea_orm::DerivePartialModel)]
#[sea_orm(entity = "watchlist_items::Entity", from_query_result)]
struct DestinationRow {
    id: i64,
    custom_rank: Option<i64>,
    tmdb_id: String,
    media_type: MediaType,
}

const TRANSFER_CHUNK_SIZE: usize = 500;
const RENUMBER_CHUNK_SIZE: usize = 400;

pub(super) async fn move_rows(
    transaction: &impl ConnectionTrait,
    destination: &WatchlistRecord,
    items: &[watchlist_items::Model],
    insertion: Option<InsertionIntent>,
) -> Result<Result<(), MoveFailure>, DbErr> {
    let first_rank = if destination.item_order_mode == ItemOrderMode::Custom {
        let existing: Vec<DestinationRow> = ItemOrderMode::Custom
            .apply_order(
                watchlist_items::Entity::find()
                    .filter(watchlist_items::Column::WatchlistId.eq(destination.id)),
            )
            .into_partial_model()
            .all(transaction)
            .await?;
        let identities: HashSet<_> = existing
            .iter()
            .map(|row| (row.tmdb_id.as_str(), row.media_type))
            .collect();
        if items
            .iter()
            .any(|item| identities.contains(&(item.tmdb_id.as_str(), item.media_type)))
        {
            return Ok(Err(MoveFailure::Duplicate));
        }
        let index = match insertion_index(&existing, insertion) {
            Ok(index) => index,
            Err(failure) => return Ok(Err(failure)),
        };
        renumber(transaction, destination.id, &existing, index, items.len()).await?;
        Some(index as i64 + 1)
    } else {
        if has_destination_duplicate(transaction, destination.id, items).await? {
            return Ok(Err(MoveFailure::Duplicate));
        }
        None
    };
    transfer_batch(transaction, items, destination.id, first_rank).await?;
    stamp_last_added(transaction, destination.id).await?;
    bump_revision(transaction, destination.id).await?;
    if let Some(source_id) = items.first().map(|item| item.watchlist_id)
        && source_id != destination.id
    {
        bump_revision(transaction, source_id).await?;
    }
    Ok(Ok(()))
}

async fn has_destination_duplicate(
    transaction: &impl ConnectionTrait,
    destination_id: i64,
    items: &[watchlist_items::Model],
) -> Result<bool, DbErr> {
    for chunk in items.chunks(TRANSFER_CHUNK_SIZE) {
        let tmdb_ids = chunk.iter().map(|item| item.tmdb_id.as_str());
        let existing: Vec<(String, MediaType)> = watchlist_items::Entity::find()
            .select_only()
            .columns([
                watchlist_items::Column::TmdbId,
                watchlist_items::Column::MediaType,
            ])
            .filter(watchlist_items::Column::WatchlistId.eq(destination_id))
            .filter(watchlist_items::Column::TmdbId.is_in(tmdb_ids))
            .into_tuple()
            .all(transaction)
            .await?;
        let existing_set: HashSet<(&str, MediaType)> = existing
            .iter()
            .map(|(tmdb_id, media_type)| (tmdb_id.as_str(), *media_type))
            .collect();
        if chunk
            .iter()
            .any(|item| existing_set.contains(&(item.tmdb_id.as_str(), item.media_type)))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn insertion_index(
    existing: &[DestinationRow],
    insertion: Option<InsertionIntent>,
) -> Result<usize, MoveFailure> {
    match insertion.unwrap_or(InsertionIntent::End) {
        InsertionIntent::Beginning => Ok(0),
        InsertionIntent::End => Ok(existing.len()),
        intent @ (InsertionIntent::Before(reference_item_id)
        | InsertionIntent::After(reference_item_id)) => existing
            .iter()
            .position(|row| row.id == reference_item_id && row.custom_rank.is_some())
            .map(|index| index + usize::from(matches!(intent, InsertionIntent::After(_))))
            .ok_or(MoveFailure::InvalidReference(Some(reference_item_id))),
    }
}

async fn renumber(
    transaction: &impl ConnectionTrait,
    destination_id: i64,
    existing: &[DestinationRow],
    insertion_index: usize,
    count: usize,
) -> Result<(), DbErr> {
    let dense = existing
        .iter()
        .enumerate()
        .all(|(index, row)| row.custom_rank == Some(index as i64 + 1));
    if dense {
        if insertion_index < existing.len() && count > 0 {
            watchlist_items::Entity::update_many()
                .col_expr(
                    watchlist_items::Column::CustomRank,
                    Expr::col(watchlist_items::Column::CustomRank).add(count as i64),
                )
                .filter(watchlist_items::Column::WatchlistId.eq(destination_id))
                .filter(watchlist_items::Column::CustomRank.gte(insertion_index as i64 + 1))
                .exec(transaction)
                .await?;
        }
        return Ok(());
    }
    let updates: Vec<(i64, i64)> = existing
        .iter()
        .enumerate()
        .filter_map(|(index, row)| {
            let rank = (index + 1 + if index >= insertion_index { count } else { 0 }) as i64;
            (row.custom_rank != Some(rank)).then_some((row.id, rank))
        })
        .collect();
    for chunk in updates.chunks(RENUMBER_CHUNK_SIZE) {
        let rank_case = chunk
            .iter()
            .fold(CaseStatement::new(), |case, &(id, rank)| {
                case.case(Expr::col(watchlist_items::Column::Id).eq(id), rank)
            });
        watchlist_items::Entity::update_many()
            .col_expr(watchlist_items::Column::CustomRank, rank_case.into())
            .filter(watchlist_items::Column::WatchlistId.eq(destination_id))
            .filter(watchlist_items::Column::Id.is_in(chunk.iter().map(|&(id, _)| id)))
            .exec(transaction)
            .await?;
    }
    Ok(())
}

async fn transfer_batch(
    transaction: &impl ConnectionTrait,
    items: &[watchlist_items::Model],
    destination_id: i64,
    first_rank: Option<i64>,
) -> Result<(), DbErr> {
    for (chunk_index, chunk) in items.chunks(TRANSFER_CHUNK_SIZE).enumerate() {
        let base_offset = (chunk_index * TRANSFER_CHUNK_SIZE) as i64;
        let inserts = chunk.iter().enumerate().map(|(offset, item)| {
            let mut active = item.clone().into_active_model();
            active.id = NotSet;
            active.watchlist_id = Set(destination_id);
            active.custom_rank = Set(first_rank.map(|rank| rank + base_offset + offset as i64));
            active
        });
        watchlist_items::Entity::insert_many(inserts)
            .exec_without_returning(transaction)
            .await?;
        watchlist_items::Entity::delete_many()
            .filter(watchlist_items::Column::Id.is_in(chunk.iter().map(|item| item.id)))
            .exec(transaction)
            .await?;
    }
    Ok(())
}
