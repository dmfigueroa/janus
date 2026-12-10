use std::collections::HashSet;

use crate::database::entities::watchlist_items;
use sea_orm::{
    ActiveValue::NotSet, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, IntoActiveModel,
    QueryFilter, QuerySelect, Set, sea_query::Expr,
};

use super::{MoveFailure, MoveSource};
use crate::features::watchlists::{
    ItemOrderMode, WatchlistRecord,
    addition::{InsertionIntent, InsertionPosition},
    storage::stamp_last_added,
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

struct DestinationRow {
    id: i64,
    rank: Option<i64>,
    tmdb_id: String,
    media_type: String,
}

pub(super) async fn move_rows(
    transaction: &impl ConnectionTrait,
    destination: &WatchlistRecord,
    items: &[watchlist_items::Model],
    insertion: &InsertionIntent,
) -> Result<Result<(), MoveFailure>, DbErr> {
    let rows: Vec<(i64, Option<i64>, String, String)> = ItemOrderMode::Custom
        .apply_order(
            watchlist_items::Entity::find()
                .select_only()
                .columns([
                    watchlist_items::Column::Id,
                    watchlist_items::Column::CustomRank,
                    watchlist_items::Column::TmdbId,
                    watchlist_items::Column::MediaType,
                ])
                .filter(watchlist_items::Column::WatchlistId.eq(destination.id)),
        )
        .into_tuple()
        .all(transaction)
        .await?;
    let existing: Vec<DestinationRow> = rows
        .into_iter()
        .map(|(id, rank, tmdb_id, media_type)| DestinationRow {
            id,
            rank,
            tmdb_id,
            media_type,
        })
        .collect();
    let identities: HashSet<_> = existing
        .iter()
        .map(|row| (row.tmdb_id.as_str(), row.media_type.as_str()))
        .collect();
    if items
        .iter()
        .any(|item| identities.contains(&(item.tmdb_id.as_str(), item.media_type.as_str())))
    {
        return Ok(Err(MoveFailure::Duplicate));
    }

    let first_rank = if destination.item_order_mode == ItemOrderMode::Custom {
        let index = match insertion_index(&existing, insertion) {
            Ok(index) => index,
            Err(failure) => return Ok(Err(failure)),
        };
        renumber(transaction, &existing, index, items.len()).await?;
        Some(index as i64 + 1)
    } else {
        None
    };
    for (offset, item) in items.iter().enumerate() {
        transfer(
            transaction,
            item,
            destination.id,
            first_rank.map(|rank| rank + offset as i64),
        )
        .await?;
    }
    stamp_last_added(transaction, destination.id).await?;
    Ok(Ok(()))
}

fn insertion_index(
    existing: &[DestinationRow],
    insertion: &InsertionIntent,
) -> Result<usize, MoveFailure> {
    let position = insertion.position.unwrap_or(InsertionPosition::End);
    match position {
        InsertionPosition::Beginning => Ok(0),
        InsertionPosition::End => Ok(existing.len()),
        InsertionPosition::Before | InsertionPosition::After => existing
            .iter()
            .position(|row| Some(row.id) == insertion.reference_item_id && row.rank.is_some())
            .map(|index| index + usize::from(position == InsertionPosition::After))
            .ok_or(MoveFailure::InvalidReference(insertion.reference_item_id)),
    }
}

async fn renumber(
    transaction: &impl ConnectionTrait,
    existing: &[DestinationRow],
    insertion_index: usize,
    count: usize,
) -> Result<(), DbErr> {
    for (index, row) in existing.iter().enumerate() {
        let rank = (index + 1 + if index >= insertion_index { count } else { 0 }) as i64;
        if row.rank != Some(rank) {
            watchlist_items::Entity::update_many()
                .col_expr(watchlist_items::Column::CustomRank, Expr::val(rank))
                .filter(watchlist_items::Column::Id.eq(row.id))
                .exec(transaction)
                .await?;
        }
    }
    Ok(())
}

async fn transfer(
    transaction: &impl ConnectionTrait,
    item: &watchlist_items::Model,
    destination_id: i64,
    rank: Option<i64>,
) -> Result<(), DbErr> {
    let mut active = item.clone().into_active_model();
    active.id = NotSet;
    active.watchlist_id = Set(destination_id);
    active.custom_rank = Set(rank);
    watchlist_items::Entity::insert(active)
        .exec_without_returning(transaction)
        .await?;
    watchlist_items::Entity::delete_by_id(item.id)
        .exec(transaction)
        .await?;
    Ok(())
}
