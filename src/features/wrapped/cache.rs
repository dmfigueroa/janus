use super::storage::LoadedWrapped;
use crate::database::entities::{annual_wrapped_snapshots, consumption_events, watchlist_items, watchlist_stats};
use sea_orm::{
    ConnectionTrait, DatabaseConnection, DbBackend, DbErr, Statement,
    sea_query::{Expr, ExprTrait, Func, Query, SimpleExpr, SubQueryStatement},
};
use std::sync::{Arc, Mutex, OnceLock};

const WRAPPED_CACHE_CAPACITY: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CacheVersion {
    max_event_id: i64,
    max_compensating_id: i64,
    total_items: i64,
    watched_items: i64,
    max_item_id: i64,
    snapshot_count: i64,
    max_frozen_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CacheKey {
    pub(super) database_path: String,
    pub(super) year: i32,
    pub(super) offset_seconds: i32,
    pub(super) current_year: i32,
}

struct CacheEntry {
    key: CacheKey,
    version: CacheVersion,
    loaded: Arc<LoadedWrapped>,
}

fn wrapped_cache() -> &'static Mutex<Vec<CacheEntry>> {
    static CACHE: OnceLock<Mutex<Vec<CacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Vec::new()))
}

pub(super) async fn lookup_cached(
    database: &DatabaseConnection,
    year: i32,
    offset_seconds: i32,
    current_year: i32,
) -> Result<(Option<Arc<LoadedWrapped>>, Option<(CacheKey, CacheVersion)>), DbErr> {
    let Some(database_path) = file_database_path(database).await? else {
        return Ok((None, None));
    };
    let key = CacheKey { database_path, year, offset_seconds, current_year };
    let version = read_cache_version(database).await?;
    if let Ok(cache) = wrapped_cache().lock()
        && let Some(hit) = cache.iter().find(|entry| entry.key == key && entry.version == version)
    {
        return Ok((Some(Arc::clone(&hit.loaded)), None));
    }
    Ok((None, Some((key, version))))
}

pub(super) fn store_cached(key: CacheKey, version: CacheVersion, loaded: Arc<LoadedWrapped>) {
    if let Ok(mut cache) = wrapped_cache().lock() {
        cache.retain(|entry| entry.key != key);
        if cache.len() >= WRAPPED_CACHE_CAPACITY {
            cache.remove(0);
        }
        cache.push(CacheEntry { key, version, loaded });
    }
}

async fn file_database_path(database: &DatabaseConnection) -> Result<Option<String>, DbErr> {
    let rows = database.query_all_raw(Statement::from_string(DbBackend::Sqlite, "PRAGMA database_list")).await?;
    for row in rows {
        let name: String = row.try_get("", "name").unwrap_or_default();
        if name == "main" {
            let file: String = row.try_get("", "file").unwrap_or_default();
            return Ok((!file.is_empty()).then_some(file));
        }
    }
    Ok(None)
}

async fn read_cache_version<C: ConnectionTrait>(database: &C) -> Result<CacheVersion, DbErr> {
    let scalar = |subquery| SimpleExpr::SubQuery(None, Box::new(SubQueryStatement::SelectStatement(subquery)));
    let max_event_id = Query::select()
        .expr(Func::coalesce([Expr::from(Func::max(Expr::col(consumption_events::Column::Id))), Expr::val(0_i64)]))
        .from(consumption_events::Entity)
        .to_owned();
    let max_compensating_id = Query::select()
        .expr(Func::coalesce([Expr::from(Func::max(Expr::col(consumption_events::Column::Id))), Expr::val(0_i64)]))
        .from(consumption_events::Entity)
        .and_where(Expr::col(consumption_events::Column::CompensatesEventId).is_not_null())
        .to_owned();
    let total_items = Query::select()
        .expr(Func::coalesce([Expr::from(Func::sum(Expr::col(watchlist_stats::Column::TotalItems))), Expr::val(0_i64)]))
        .from(watchlist_stats::Entity)
        .to_owned();
    let watched_items = Query::select()
        .expr(Func::coalesce([
            Expr::from(Func::sum(Expr::col(watchlist_stats::Column::WatchedItems))),
            Expr::val(0_i64),
        ]))
        .from(watchlist_stats::Entity)
        .to_owned();
    let max_item_id = Query::select()
        .expr(Func::coalesce([Expr::from(Func::max(Expr::col(watchlist_items::Column::Id))), Expr::val(0_i64)]))
        .from(watchlist_items::Entity)
        .to_owned();
    let snapshot_count = Query::select()
        .expr(Func::count(Expr::col(annual_wrapped_snapshots::Column::Year)))
        .from(annual_wrapped_snapshots::Entity)
        .to_owned();
    let max_frozen_at = Query::select()
        .expr(Func::coalesce([
            Expr::from(Func::max(Expr::col(annual_wrapped_snapshots::Column::FrozenAt))),
            Expr::val(""),
        ]))
        .from(annual_wrapped_snapshots::Entity)
        .to_owned();
    let query = Query::select()
        .expr(scalar(max_event_id))
        .expr(scalar(max_compensating_id))
        .expr(scalar(total_items))
        .expr(scalar(watched_items))
        .expr(scalar(max_item_id))
        .expr(scalar(snapshot_count))
        .expr(scalar(max_frozen_at))
        .to_owned();
    let Some(row) = database.query_one(&query).await? else {
        return Ok(CacheVersion {
            max_event_id: 0,
            max_compensating_id: 0,
            total_items: 0,
            watched_items: 0,
            max_item_id: 0,
            snapshot_count: 0,
            max_frozen_at: String::new(),
        });
    };
    Ok(CacheVersion {
        max_event_id: row.try_get_by_index(0)?,
        max_compensating_id: row.try_get_by_index(1)?,
        total_items: row.try_get_by_index(2)?,
        watched_items: row.try_get_by_index(3)?,
        max_item_id: row.try_get_by_index(4)?,
        snapshot_count: row.try_get_by_index(5)?,
        max_frozen_at: row.try_get_by_index(6)?,
    })
}
