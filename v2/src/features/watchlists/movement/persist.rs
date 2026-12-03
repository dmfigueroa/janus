use std::collections::HashSet;

use sea_orm::{ConnectionTrait, DbErr, QueryResult};

use super::{MoveFailure, MoveSource};
use crate::features::watchlists::{
    ItemOrderMode, WatchlistRecord,
    addition::{InsertionIntent, InsertionPosition},
    storage::{stamp_last_added, statement},
};

pub(super) struct MoveRow {
    id: i64,
    pub(super) watchlist_id: i64,
    pub(super) title: String,
    tmdb_id: String,
    media_type: String,
}

impl MoveRow {
    fn from_row(row: &QueryResult) -> Result<Self, DbErr> {
        Ok(Self {
            id: row.try_get("", "id")?,
            watchlist_id: row.try_get("", "watchlist_id")?,
            title: row.try_get("", "title")?,
            tmdb_id: row.try_get("", "tmdb_id")?,
            media_type: row.try_get("", "media_type")?,
        })
    }

    fn identity(&self) -> (&str, &str) {
        (&self.tmdb_id, &self.media_type)
    }
}

pub(super) async fn select_source(
    transaction: &impl ConnectionTrait,
    source: &MoveSource<'_>,
) -> Result<Result<Vec<MoveRow>, MoveFailure>, DbErr> {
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
            return select_parent(transaction, watchlist_id, parent_id, "").await;
        }
    };
    let Some(row) = transaction
        .query_one_raw(statement(
            "SELECT id, watchlist_id, title, tmdb_id, media_type, parent_id FROM watchlist_items \
         WHERE id = ? AND watchlist_id = COALESCE(?, watchlist_id)",
            vec![item_id.into(), watchlist_id.into()],
        ))
        .await?
    else {
        return Ok(Err(MoveFailure::ItemNotFound));
    };
    if let MoveSource::ParentFromItem { watchlist_id, .. } = *source {
        let parent_id: Option<String> = row.try_get("", "parent_id")?;
        let Some(parent_id) = parent_id.filter(|id| !id.is_empty()) else {
            return Ok(Err(MoveFailure::NoParentGroup));
        };
        return select_parent(
            transaction,
            watchlist_id,
            &parent_id,
            &format!("ORDER BY {}", ItemOrderMode::Custom.order_sql()),
        )
        .await;
    }
    Ok(Ok(vec![MoveRow::from_row(&row)?]))
}

async fn select_parent(
    transaction: &impl ConnectionTrait,
    watchlist_id: i64,
    parent_id: &str,
    order: &str,
) -> Result<Result<Vec<MoveRow>, MoveFailure>, DbErr> {
    let rows = transaction
        .query_all_raw(statement(
            &format!(
                "SELECT id, watchlist_id, title, tmdb_id, media_type FROM watchlist_items \
                  WHERE watchlist_id = ? AND parent_id = ? {order}"
            ),
            vec![watchlist_id.into(), parent_id.to_owned().into()],
        ))
        .await?;
    if rows.is_empty() {
        return Ok(Err(MoveFailure::ParentNotFound));
    }
    Ok(Ok(rows
        .iter()
        .map(MoveRow::from_row)
        .collect::<Result<_, _>>()?))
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
    items: &[MoveRow],
    insertion: &InsertionIntent,
) -> Result<Result<(), MoveFailure>, DbErr> {
    let order = ItemOrderMode::Custom.order_sql();
    let rows = transaction
        .query_all_raw(statement(
            &format!(
                "SELECT id, custom_rank, tmdb_id, media_type FROM watchlist_items \
                  WHERE watchlist_id = ? ORDER BY {order}"
            ),
            vec![destination.id.into()],
        ))
        .await?;
    let existing: Vec<DestinationRow> = rows
        .iter()
        .map(|row| {
            Ok(DestinationRow {
                id: row.try_get("", "id")?,
                rank: row.try_get("", "custom_rank")?,
                tmdb_id: row.try_get("", "tmdb_id")?,
                media_type: row.try_get("", "media_type")?,
            })
        })
        .collect::<Result<_, DbErr>>()?;
    let identities: HashSet<_> = existing
        .iter()
        .map(|row| (row.tmdb_id.as_str(), row.media_type.as_str()))
        .collect();
    if items
        .iter()
        .any(|item| identities.contains(&item.identity()))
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
            item.id,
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
            transaction
                .execute_raw(statement(
                    "UPDATE watchlist_items SET custom_rank = ? WHERE id = ?",
                    vec![rank.into(), row.id.into()],
                ))
                .await?;
        }
    }
    Ok(())
}

async fn transfer(
    transaction: &impl ConnectionTrait,
    item_id: i64,
    destination_id: i64,
    rank: Option<i64>,
) -> Result<(), DbErr> {
    transaction.execute_raw(statement(
        "INSERT INTO watchlist_items (watchlist_id, custom_rank, tmdb_id, source, media_type, title, \
         parent_id, parent_title, season, episode, poster_path, release_date, vote_average, runtime, \
         is_watched, authors, added_at) \
         SELECT ?, ?, tmdb_id, source, media_type, title, parent_id, parent_title, season, episode, \
         poster_path, release_date, vote_average, runtime, is_watched <> 0, authors, added_at \
         FROM watchlist_items WHERE id = ?",
        vec![destination_id.into(), rank.into(), item_id.into()],
    )).await?;
    transaction
        .execute_raw(statement(
            "DELETE FROM watchlist_items WHERE id = ?",
            vec![item_id.into()],
        ))
        .await?;
    Ok(())
}
