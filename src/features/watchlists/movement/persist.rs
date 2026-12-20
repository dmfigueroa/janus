use super::{MoveFailure, MoveSource};
use crate::database::entities::watchlist_items::{self, Column, Entity};
use crate::features::watchlists::{
    ItemOrderMode, MediaType, WatchlistRecord,
    addition::InsertionIntent,
    item_order,
    storage::{bump_revision, stamp_last_added},
};
use sea_orm::{
    ActiveValue::NotSet, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, IntoActiveModel,
    QueryFilter, QuerySelect, Set,
};
use std::collections::HashSet;

const TRANSFER_CHUNK_SIZE: usize = 500;

#[derive(sea_orm::DerivePartialModel)]
#[sea_orm(entity = "watchlist_items::Entity", from_query_result)]
struct DestinationRow {
    id: i64,
    custom_rank: Option<i64>,
    tmdb_id: String,
    media_type: MediaType,
}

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
        } => return select_parent(transaction, watchlist_id, parent_id, None).await,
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
    let mut query = Entity::find()
        .filter(Column::WatchlistId.eq(watchlist_id))
        .filter(Column::ParentId.eq(parent_id));
    if let Some(mode) = order {
        query = mode.apply_order(query);
    }
    let rows = query.all(transaction).await?;
    Ok(if rows.is_empty() {
        Err(MoveFailure::ParentNotFound)
    } else {
        Ok(rows)
    })
}

pub(super) async fn move_rows(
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
        Entity::insert_many(inserts)
            .exec_without_returning(transaction)
            .await?;
        Entity::delete_many()
            .filter(Column::Id.is_in(chunk.iter().map(|item| item.id)))
            .exec(transaction)
            .await?;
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
    let identities: HashSet<_> = existing
        .iter()
        .map(|r| (r.tmdb_id.as_str(), r.media_type))
        .collect();
    if items
        .iter()
        .any(|item| identities.contains(&(item.tmdb_id.as_str(), item.media_type)))
    {
        return Ok(Err(MoveFailure::Duplicate));
    }
    let index = match insertion.unwrap_or(InsertionIntent::End) {
        InsertionIntent::Beginning => 0,
        InsertionIntent::End => existing.len(),
        intent @ (InsertionIntent::Before(id) | InsertionIntent::After(id)) => {
            let Some(position) = existing
                .iter()
                .position(|r| r.id == id && r.custom_rank.is_some())
            else {
                return Ok(Err(MoveFailure::InvalidReference(Some(id))));
            };
            position + usize::from(matches!(intent, InsertionIntent::After(_)))
        }
    };
    if item_order::is_dense(existing.iter().map(|r| r.custom_rank)) {
        if index < existing.len() && !items.is_empty() {
            item_order::shift(
                transaction,
                destination_id,
                index as i64 + 1,
                None,
                items.len() as i64,
            )
            .await?;
        }
    } else {
        let updates: Vec<(i64, i64)> = existing
            .iter()
            .enumerate()
            .filter_map(|(offset, r)| {
                let rank = (offset + 1 + if offset >= index { items.len() } else { 0 }) as i64;
                (r.custom_rank != Some(rank)).then_some((r.id, rank))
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
            existing.iter().map(|(id, mt)| (id.as_str(), *mt)).collect();
        if chunk
            .iter()
            .any(|item| existing_set.contains(&(item.tmdb_id.as_str(), item.media_type)))
        {
            return Ok(true);
        }
    }
    Ok(false)
}
