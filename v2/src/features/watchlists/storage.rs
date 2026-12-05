use sea_orm::{
    ConnectionTrait, DbBackend, DbErr, FromQueryResult, QueryResult, SqliteTransactionMode,
    Statement, TransactionOptions,
};
use std::collections::HashMap;

use crate::database::{Watchlist as WatchlistRow, WatchlistItem as WatchlistItemRow};

use super::ItemOrderMode;
use super::MediaType;
use super::snapshot::{WatchlistItem, WatchlistRecord};

/// Stored item counts read without loading item rows.
#[derive(Clone, Copy)]
pub(super) struct ItemCounts {
    pub total_items: usize,
    pub watched_items: usize,
}

/// The cover and next unwatched item selected for one summary.
pub(super) struct SelectedSummary {
    pub next_unwatched: Option<WatchlistItem>,
    pub cover_item: WatchlistItem,
}

pub(super) fn statement(sql: &str, values: Vec<sea_orm::Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Sqlite, sql, values)
}

pub(super) fn immediate() -> TransactionOptions {
    TransactionOptions {
        sqlite_transaction_mode: Some(SqliteTransactionMode::Immediate),
        ..TransactionOptions::default()
    }
}

// v1 binds new watchlists to the back of the global rotation with the same
// millisecond-monotonic timestamp expression used for watched/skipped lists.
pub(super) const NEXT_ROTATION_POSITION: &str = "strftime('%Y-%m-%d %H:%M:%f', MAX(\
  julianday('now'),\
  COALESCE((SELECT MAX(julianday(last_watched_at)) FROM watchlists), 0) + 1.0 / 86400000\
))";

pub(super) async fn stamp_last_added(
    transaction: &impl ConnectionTrait,
    watchlist_id: i64,
) -> Result<(), DbErr> {
    // Match v1: Drizzle `$onUpdate` advances `updated_at` whenever
    // `last_item_added_at` is written. SeaORM raw SQL must set both.
    transaction
        .execute_raw(statement(
            "UPDATE watchlists SET last_item_added_at = CURRENT_TIMESTAMP, updated_at = CURRENT_TIMESTAMP WHERE id = ?",
            vec![watchlist_id.into()],
        ))
        .await?;
    Ok(())
}

/// Reads and decodes one watchlist row.
pub(super) async fn watchlist<C: ConnectionTrait>(
    database: &C,
    id: i64,
) -> Result<Option<WatchlistRecord>, DbErr> {
    database
        .query_one_raw(statement(
            "SELECT * FROM watchlists WHERE id = ?",
            vec![id.into()],
        ))
        .await?
        .as_ref()
        .map(record)
        .transpose()
}

/// Reads and decodes every watchlist row.
pub(super) async fn headers<C: ConnectionTrait>(
    database: &C,
) -> Result<Vec<WatchlistRecord>, DbErr> {
    database
        .query_all_raw(statement("SELECT * FROM watchlists", vec![]))
        .await?
        .iter()
        .map(record)
        .collect()
}

pub(super) async fn item_in_watchlist<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    item_id: i64,
) -> Result<Option<WatchlistItem>, DbErr> {
    database
        .query_one_raw(statement(
            "SELECT * FROM watchlist_items WHERE id = ? AND watchlist_id = ?",
            vec![item_id.into(), watchlist_id.into()],
        ))
        .await?
        .as_ref()
        .map(item)
        .transpose()
}

/// Reads one watchlist's items in its stored order.
pub(super) async fn items<C: ConnectionTrait>(
    database: &C,
    id: i64,
    mode: ItemOrderMode,
) -> Result<Vec<WatchlistItem>, DbErr> {
    database
        .query_all_raw(statement(
            &format!(
                "SELECT * FROM watchlist_items WHERE watchlist_id=? ORDER BY {}",
                mode.order_sql()
            ),
            vec![id.into()],
        ))
        .await?
        .iter()
        .map(item)
        .collect()
}

/// Reads stored total and watched counts for the given watchlists that have
/// items.
pub(super) async fn counts_for<C: ConnectionTrait>(
    database: &C,
    watchlist_ids: &[i64],
) -> Result<HashMap<i64, ItemCounts>, DbErr> {
    if watchlist_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let placeholders = vec!["?"; watchlist_ids.len()].join(",");
    let values = watchlist_ids.iter().map(|id| (*id).into()).collect();
    database
        .query_all_raw(statement(
            &format!(
                "SELECT watchlist_id, count(*) AS total,\
                 sum(CASE WHEN is_watched THEN 1 ELSE 0 END) AS watched \
                 FROM watchlist_items WHERE watchlist_id IN ({placeholders}) \
                 GROUP BY watchlist_id"
            ),
            values,
        ))
        .await?
        .iter()
        .map(|row| {
            Ok((
                row.try_get("", "watchlist_id")?,
                ItemCounts {
                    total_items: row.try_get::<i64>("", "total")? as usize,
                    watched_items: row.try_get::<Option<i64>>("", "watched")?.unwrap_or(0) as usize,
                },
            ))
        })
        .collect()
}

pub(super) async fn item_order_mode<C: ConnectionTrait>(
    database: &C,
    id: i64,
) -> Result<Option<ItemOrderMode>, DbErr> {
    let Some(row) = database
        .query_one_raw(statement(
            "SELECT item_order_mode FROM watchlists WHERE id=?",
            vec![id.into()],
        ))
        .await?
    else {
        return Ok(None);
    };
    Ok(Some(ItemOrderMode::from_stored(
        &row.try_get::<String>("", "item_order_mode")?,
    )?))
}

pub(super) async fn summary_selections<C: ConnectionTrait>(
    database: &C,
    watchlist_ids: &[i64],
    mode: ItemOrderMode,
) -> Result<HashMap<i64, SelectedSummary>, DbErr> {
    if watchlist_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let placeholders = vec!["?"; watchlist_ids.len()].join(",");
    let order = mode.order_sql();
    let sql = format!(
        "SELECT * FROM (\
           SELECT watchlist_items.*,\
             row_number() OVER (\
               PARTITION BY watchlist_id ORDER BY is_watched, {order}\
             ) AS cover_rank \
           FROM watchlist_items WHERE watchlist_id IN ({placeholders})\
         ) WHERE cover_rank=1"
    );
    let values = watchlist_ids.iter().map(|id| (*id).into()).collect();
    database
        .query_all_raw(statement(&sql, values))
        .await?
        .iter()
        .map(|row| {
            let watchlist_id = row.try_get::<i64>("", "watchlist_id")?;
            let cover_item = item(row)?;
            let next_unwatched = cover_item.is_unwatched().then(|| cover_item.clone());
            Ok((
                watchlist_id,
                SelectedSummary {
                    next_unwatched,
                    cover_item,
                },
            ))
        })
        .collect()
}

pub(super) fn record(row: &QueryResult) -> Result<WatchlistRecord, DbErr> {
    let stored = WatchlistRow::from_query_result(row, "")?;
    Ok(WatchlistRecord {
        id: stored.id,
        name: stored.name,
        description: stored.description,
        item_order_mode: ItemOrderMode::from_stored(&stored.item_order_mode)?,
        created_at: stored.created_at,
        updated_at: stored.updated_at,
        last_watched_at: stored.last_watched_at,
        last_item_added_at: stored.last_item_added_at,
        paused_at: stored.paused_at,
    })
}

fn item(row: &QueryResult) -> Result<WatchlistItem, DbErr> {
    let stored = WatchlistItemRow::from_query_result(row, "")?;
    let authors = match stored.authors {
        Some(value) => {
            Some(serde_json::from_str(&value).map_err(|error| DbErr::Custom(error.to_string()))?)
        }
        None => None,
    };
    Ok(WatchlistItem {
        id: stored.id,
        watchlist_id: stored.watchlist_id,
        tmdb_id: stored.tmdb_id,
        source: stored.source,
        media_type: MediaType::from_stored(&stored.media_type)?,
        title: stored.title,
        parent_id: stored.parent_id,
        parent_title: stored.parent_title,
        season: stored.season,
        episode: stored.episode,
        poster_path: stored.poster_path,
        release_date: stored.release_date,
        vote_average: stored.vote_average,
        runtime: stored.runtime,
        custom_rank: stored.custom_rank,
        is_watched: stored.is_watched,
        authors,
        added_at: stored.added_at,
    })
}
