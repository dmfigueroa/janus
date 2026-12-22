//! SQLite reads and materialized annual snapshot storage for year-in-review.

use super::events::now_rfc3339;
use super::model::{WrappedOrigin, WrappedReport};
use super::project::{
    CompensationEvent, local_date, parse_utc_timestamp, project_year_with_compensated, resolve_compensated_event_ids,
};
use crate::database::entities::{
    annual_wrapped_snapshots, consumption_event_type::ConsumptionEventType as EventType, consumption_events,
    media_type::MediaType, watchlist_items, watchlist_stats,
};
use crate::features::watchlists::storage::immediate;
use chrono::{Datelike, FixedOffset, Local, NaiveDate};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, DbBackend, DbErr, EntityTrait, FromQueryResult, QueryFilter,
    QueryOrder, QuerySelect, Set, Statement, TransactionTrait,
    sea_query::{Alias, Expr, ExprTrait, Func, OnConflict, Query},
};
use std::{
    collections::{BTreeSet, HashSet},
    sync::{Arc, Mutex, OnceLock},
};

const WRAPPED_CACHE_CAPACITY: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
struct CacheVersion {
    max_event_id: i64,
    max_compensating_id: i64,
    total_items: i64,
    watched_items: i64,
    max_item_id: i64,
    snapshot_count: i64,
    max_frozen_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CacheKey {
    database_path: String,
    year: i32,
    offset_seconds: i32,
    current_year: i32,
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
        .expr(sea_orm::sea_query::SimpleExpr::SubQuery(
            None,
            Box::new(sea_orm::sea_query::SubQueryStatement::SelectStatement(max_event_id)),
        ))
        .expr(sea_orm::sea_query::SimpleExpr::SubQuery(
            None,
            Box::new(sea_orm::sea_query::SubQueryStatement::SelectStatement(max_compensating_id)),
        ))
        .expr(sea_orm::sea_query::SimpleExpr::SubQuery(
            None,
            Box::new(sea_orm::sea_query::SubQueryStatement::SelectStatement(total_items)),
        ))
        .expr(sea_orm::sea_query::SimpleExpr::SubQuery(
            None,
            Box::new(sea_orm::sea_query::SubQueryStatement::SelectStatement(watched_items)),
        ))
        .expr(sea_orm::sea_query::SimpleExpr::SubQuery(
            None,
            Box::new(sea_orm::sea_query::SubQueryStatement::SelectStatement(max_item_id)),
        ))
        .expr(sea_orm::sea_query::SimpleExpr::SubQuery(
            None,
            Box::new(sea_orm::sea_query::SubQueryStatement::SelectStatement(snapshot_count)),
        ))
        .expr(sea_orm::sea_query::SimpleExpr::SubQuery(
            None,
            Box::new(sea_orm::sea_query::SubQueryStatement::SelectStatement(max_frozen_at)),
        ))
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

pub fn local_timezone_offset() -> FixedOffset {
    *Local::now().offset()
}

pub fn current_local_year(offset: FixedOffset) -> i32 {
    chrono::Utc::now().with_timezone(&offset).year()
}

pub fn seasonal_review_year(date: NaiveDate) -> Option<i32> {
    match (date.month(), date.day()) {
        (12, 15..=31) => Some(date.year()),
        (1, 1..=15) => Some(date.year() - 1),
        _ => None,
    }
}

pub fn current_seasonal_review_year(offset: FixedOffset) -> Option<i32> {
    seasonal_review_year(chrono::Utc::now().with_timezone(&offset).date_naive())
}

#[derive(Clone, Debug)]
pub struct LoadedWrapped {
    pub report: WrappedReport,
    pub available_years: Vec<i32>,
    pub can_freeze: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WrappedLoadScope {
    Full,
    Breakdown,
    WallChunk,
}

fn year_query_bounds(year: i32) -> (String, String) {
    // +/-3 day buffer covers max stored RFC3339 offset (+/-14h) combined with viewer offset (-12h..+14h).
    (format!("{:04}-12-29", year - 1), format!("{:04}-01-04", year + 1))
}

async fn load_frozen_years<C: ConnectionTrait>(database: &C) -> Result<Vec<i32>, DbErr> {
    use annual_wrapped_snapshots::{Column, Entity};
    Entity::find().select_only().column(Column::Year).order_by_desc(Column::Year).into_tuple().all(database).await
}

async fn load_frozen_snapshot<C: ConnectionTrait>(
    database: &C,
    year: i32,
    offset: FixedOffset,
) -> Result<Option<WrappedReport>, DbErr> {
    let Some(snapshot) = annual_wrapped_snapshots::Entity::find_by_id(year).one(database).await? else {
        return Ok(None);
    };
    if snapshot.timezone_offset_seconds != offset.local_minus_utc() {
        return Ok(None);
    }
    let Ok(mut report) = serde_json::from_str::<WrappedReport>(&snapshot.payload_json) else {
        return Ok(None);
    };
    report.origin = WrappedOrigin::Frozen { frozen_at: snapshot.frozen_at };
    Ok(Some(report))
}

#[derive(FromQueryResult)]
struct CompensationMetadataRow {
    id: i64,
    event_type: EventType,
    compensates_event_id: Option<i64>,
    watchlist_id: i64,
    item_id: Option<i64>,
    canonical_work_key: Option<String>,
}

async fn load_compensated_event_ids<C: ConnectionTrait>(database: &C) -> Result<HashSet<i64>, DbErr> {
    use consumption_events::{Column, Entity};
    let compensating_types =
        [EventType::ItemUnwatched, EventType::WatchlistSkipUndone, EventType::WatchlistUncompleted];
    let compensating_targets: Vec<Option<i64>> = Entity::find()
        .select_only()
        .column(Column::CompensatesEventId)
        .filter(Column::EventType.is_in(compensating_types))
        .into_tuple()
        .all(database)
        .await?;
    if compensating_targets.iter().all(Option::is_some) {
        return Ok(compensating_targets.into_iter().flatten().collect());
    }
    let all_rows = Entity::find()
        .select_only()
        .columns([
            Column::Id,
            Column::EventType,
            Column::CompensatesEventId,
            Column::WatchlistId,
            Column::ItemId,
            Column::CanonicalWorkKey,
        ])
        .order_by_asc(Column::Id)
        .into_model::<CompensationMetadataRow>()
        .all(database)
        .await?;
    Ok(resolve_compensated_event_ids(all_rows.iter().map(|row| CompensationEvent {
        id: row.id,
        event_type: row.event_type,
        compensates_event_id: row.compensates_event_id,
        watchlist_id: row.watchlist_id,
        item_id: row.item_id,
        canonical_work_key: row.canonical_work_key.as_deref(),
    })))
}

async fn load_distinct_event_years<C: ConnectionTrait>(database: &C) -> Result<Vec<i32>, DbErr> {
    let mut candidate_years = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut query = Query::select();
        query
            .expr(Func::cust("substr").arg(Expr::col(consumption_events::Column::OccurredAt)).arg(1_i32).arg(4_i32))
            .from(consumption_events::Entity)
            .and_where(Expr::col(consumption_events::Column::OccurredAt).is_not_null())
            .order_by(consumption_events::Column::OccurredAt, sea_orm::sea_query::Order::Asc)
            .limit(1);
        if let Some(ref min_stamp) = cursor {
            query.and_where(Expr::col(consumption_events::Column::OccurredAt).gte(min_stamp.as_str()));
        }
        let Some(row) = database.query_one(&query).await? else {
            break;
        };
        let prefix: String = row.try_get_by_index(0)?;
        let Ok(year) = prefix.parse::<i32>() else {
            break;
        };
        candidate_years.push(year);
        cursor = Some(format!("{:04}-01-01", year + 1));
    }
    Ok(candidate_years)
}

async fn load_available_years_with_compensated<C: ConnectionTrait>(
    database: &C,
    frozen_years: &[i32],
    compensated_ids: &HashSet<i64>,
    current_year: i32,
    offset: FixedOffset,
) -> Result<Vec<i32>, DbErr> {
    use consumption_events::{Column, Entity};
    let mut years: BTreeSet<i32> = std::iter::once(current_year).chain(frozen_years.iter().copied()).collect();
    let candidates = load_distinct_event_years(database).await?;
    for candidate_year in candidates {
        let interior_start = format!("{candidate_year:04}-01-04");
        let interior_end = format!("{candidate_year:04}-12-29");
        let mut interior_query = Entity::find()
            .select_only()
            .columns([Column::Id, Column::OccurredAt])
            .filter(Column::OccurredAt.gte(interior_start))
            .filter(Column::OccurredAt.lt(interior_end));
        if compensated_ids.is_empty() {
            interior_query = interior_query.limit(1);
        } else {
            let compensating = Alias::new("comp");
            let is_comp = Query::select()
                .expr(Expr::val(1))
                .from_as(Entity, compensating.clone())
                .and_where(Expr::col((compensating, Column::CompensatesEventId)).equals((Entity, Column::Id)))
                .to_owned();
            interior_query = interior_query.filter(Expr::exists(is_comp).not()).limit(1);
        }
        let interior_hit: Vec<(i64, Option<String>)> = interior_query.into_tuple().all(database).await?;
        let interior_confirmed = interior_hit.iter().any(|(id, ts)| {
            !compensated_ids.contains(id)
                && ts
                    .as_deref()
                    .and_then(parse_utc_timestamp)
                    .is_some_and(|t| local_date(t, offset).year() == candidate_year)
        });
        if interior_confirmed {
            years.insert(candidate_year);
        }
        for (start, end) in [
            (format!("{candidate_year:04}-01-01"), format!("{candidate_year:04}-01-04")),
            (format!("{candidate_year:04}-12-29"), format!("{:04}-01-01", candidate_year + 1)),
        ] {
            let boundary_rows: Vec<(i64, Option<String>)> = Entity::find()
                .select_only()
                .columns([Column::Id, Column::OccurredAt])
                .filter(Column::OccurredAt.gte(start))
                .filter(Column::OccurredAt.lt(end))
                .into_tuple()
                .all(database)
                .await?;
            for (event_id, occurred_at) in boundary_rows {
                if !compensated_ids.contains(&event_id)
                    && let Some(timestamp) = occurred_at.as_deref().and_then(parse_utc_timestamp)
                {
                    years.insert(local_date(timestamp, offset).year());
                }
            }
        }
    }
    Ok(years.into_iter().rev().collect())
}

async fn load_last_event_id<C: ConnectionTrait>(database: &C) -> Result<i64, DbErr> {
    use consumption_events::{Column, Entity};
    Ok(Entity::find()
        .select_only()
        .column(Column::Id)
        .order_by_desc(Column::Id)
        .into_tuple::<i64>()
        .one(database)
        .await?
        .unwrap_or(0))
}

async fn load_year_events<C: ConnectionTrait>(
    database: &C,
    year: i32,
    watched_only: bool,
) -> Result<Vec<consumption_events::Model>, DbErr> {
    use consumption_events::{Column, Entity};
    let (start_bound, end_bound) = year_query_bounds(year);
    let mut query = Entity::find().filter(Column::OccurredAt.gte(start_bound)).filter(Column::OccurredAt.lt(end_bound));
    if watched_only {
        query = query.filter(Column::EventType.eq(EventType::ItemWatched));
    }
    let mut events = query.all(database).await?;
    events.sort_unstable_by_key(|event| event.id);
    Ok(events)
}

async fn load_year_intake<C: ConnectionTrait>(database: &C, year: i32) -> Result<Vec<(String, String)>, DbErr> {
    use watchlist_items::{Column, Entity};
    let key_expr = Expr::cust(
        "CASE WHEN trim(tmdb_id) != '' \
            THEN lower(trim(source)) || ':' || media_type || ':' || trim(tmdb_id) \
            ELSE lower(trim(source)) || ':' || media_type || ':' || lower(trim(COALESCE(parent_title, ''))) || ':' || lower(trim(title)) END",
    );
    let (start_bound, end_bound) = year_query_bounds(year);
    let interior_start = format!("{year:04}-01-04");
    let interior_end = format!("{year:04}-12-29");
    let mid_year_stamp = format!("{year:04}-06-15T12:00:00Z");

    let interior_query = Query::select()
        .distinct()
        .expr(key_expr.clone())
        .from(Entity)
        .and_where(Expr::col(Column::AddedAt).gte(interior_start.as_str()))
        .and_where(Expr::col(Column::AddedAt).lt(interior_end.as_str()))
        .to_owned();
    let boundary_query = Query::select()
        .expr(key_expr)
        .column(Column::AddedAt)
        .from(Entity)
        .and_where(
            Expr::col(Column::AddedAt)
                .gte(start_bound.as_str())
                .and(Expr::col(Column::AddedAt).lt(interior_start.as_str()))
                .or(Expr::col(Column::AddedAt)
                    .gte(interior_end.as_str())
                    .and(Expr::col(Column::AddedAt).lt(end_bound.as_str()))),
        )
        .to_owned();
    let (interior_rows, boundary_rows) =
        tokio::try_join!(database.query_all(&interior_query), database.query_all(&boundary_query))?;
    let mut results = Vec::with_capacity(interior_rows.len() + boundary_rows.len());
    for row in interior_rows {
        let key: String = row.try_get_by_index(0)?;
        results.push((key, mid_year_stamp.clone()));
    }
    for row in boundary_rows {
        let key: String = row.try_get_by_index(0)?;
        let added_at: String = row.try_get_by_index(1)?;
        results.push((key, added_at));
    }
    Ok(results)
}

async fn load_completed_parents<C: ConnectionTrait>(database: &C) -> Result<HashSet<(String, MediaType)>, DbErr> {
    let parent_key_expression = Expr::cust("lower(COALESCE(NULLIF(trim(parent_id), ''), trim(parent_title)))");
    let query = Query::select()
        .expr_as(parent_key_expression.clone(), Alias::new("parent_key"))
        .column(watchlist_items::Column::MediaType)
        .from(watchlist_items::Entity)
        .and_where(Expr::col(watchlist_items::Column::MediaType).is_in([
            MediaType::Episode.as_str(),
            MediaType::Comic.as_str(),
            MediaType::Anime.as_str(),
            MediaType::Manga.as_str(),
        ]))
        .and_where(Expr::col(watchlist_items::Column::ParentTitle).is_not_null())
        .and_where(Expr::cust("trim(parent_title) != ''"))
        .group_by_columns([watchlist_items::Column::WatchlistId, watchlist_items::Column::MediaType])
        .add_group_by([parent_key_expression])
        .and_having(Expr::cust("COUNT(*) > 0 AND SUM(CASE WHEN is_watched != 0 THEN 1 ELSE 0 END) = COUNT(*)"))
        .to_owned();
    Ok(database
        .query_all(&query)
        .await?
        .into_iter()
        .filter_map(|row| {
            let parent_key = row.try_get_by_index::<String>(0).ok()?;
            let media_type = MediaType::parse(&row.try_get_by_index::<String>(1).ok()?)?;
            Some((parent_key, media_type))
        })
        .collect())
}

async fn project_year_from_database<C: ConnectionTrait>(
    database: &C,
    compensated_ids: &HashSet<i64>,
    year: i32,
    offset: FixedOffset,
    origin: WrappedOrigin,
    scope: WrappedLoadScope,
) -> Result<WrappedReport, DbErr> {
    let watched_only = scope == WrappedLoadScope::WallChunk;
    let load_intake =
        async { if scope == WrappedLoadScope::Full { load_year_intake(database, year).await } else { Ok(Vec::new()) } };
    let load_parents = async {
        if scope == WrappedLoadScope::WallChunk { Ok(HashSet::new()) } else { load_completed_parents(database).await }
    };
    let (events, intake_works, completed_parents) =
        tokio::try_join!(load_year_events(database, year, watched_only), load_intake, load_parents)?;
    Ok(project_year_with_compensated(&events, compensated_ids, &intake_works, &completed_parents, year, offset, origin))
}

pub(crate) async fn load_wrapped_year_for_scope(
    database: &DatabaseConnection,
    year: i32,
    offset: FixedOffset,
    scope: WrappedLoadScope,
) -> Result<Arc<LoadedWrapped>, DbErr> {
    let current_year = current_local_year(offset);
    let cache_context = match file_database_path(database).await? {
        Some(database_path) => {
            let key = CacheKey { database_path, year, offset_seconds: offset.local_minus_utc(), current_year };
            let version = read_cache_version(database).await?;
            if let Ok(cache) = wrapped_cache().lock()
                && let Some(hit) = cache.iter().find(|entry| entry.key == key && entry.version == version)
            {
                return Ok(Arc::clone(&hit.loaded));
            }
            Some((key, version))
        }
        None => None,
    };
    let effective_scope = if cache_context.is_some() { WrappedLoadScope::Full } else { scope };
    let loaded = if year < current_year
        && let Some(report) = load_frozen_snapshot(database, year, offset).await?
    {
        let available_years = if effective_scope == WrappedLoadScope::Full {
            load_available_years(database, offset).await?
        } else {
            Vec::new()
        };
        LoadedWrapped { report, available_years, can_freeze: false }
    } else {
        let compensated_ids = load_compensated_event_ids(database).await?;
        let load_years = async {
            if effective_scope == WrappedLoadScope::Full {
                let frozen_years = load_frozen_years(database).await?;
                load_available_years_with_compensated(database, &frozen_years, &compensated_ids, current_year, offset)
                    .await
            } else {
                Ok(Vec::new())
            }
        };
        let (available_years, report) = tokio::try_join!(
            load_years,
            project_year_from_database(database, &compensated_ids, year, offset, WrappedOrigin::Live, effective_scope),
        )?;
        LoadedWrapped { report, available_years, can_freeze: year < current_year }
    };
    let loaded = Arc::new(loaded);
    if let Some((key, version)) = cache_context
        && let Ok(mut cache) = wrapped_cache().lock()
    {
        cache.retain(|entry| entry.key != key);
        if cache.len() >= WRAPPED_CACHE_CAPACITY {
            cache.remove(0);
        }
        cache.push(CacheEntry { key, version, loaded: Arc::clone(&loaded) });
    }
    Ok(loaded)
}

pub async fn load_wrapped_year(
    database: &DatabaseConnection,
    year: i32,
    offset: FixedOffset,
) -> Result<LoadedWrapped, DbErr> {
    load_wrapped_year_for_scope(database, year, offset, WrappedLoadScope::Full).await.map(|loaded| (*loaded).clone())
}

pub async fn freeze_wrapped_year(
    database: &DatabaseConnection,
    year: i32,
    offset: FixedOffset,
) -> Result<WrappedReport, DbErr> {
    use annual_wrapped_snapshots::{ActiveModel, Column, Entity};
    let transaction = database.begin_with_options(immediate()).await?;
    let compensated_ids = load_compensated_event_ids(&transaction).await?;
    let last_event_id = load_last_event_id(&transaction).await?;
    let frozen_at = now_rfc3339();
    let report = project_year_from_database(
        &transaction,
        &compensated_ids,
        year,
        offset,
        WrappedOrigin::Frozen { frozen_at: frozen_at.clone() },
        WrappedLoadScope::Full,
    )
    .await?;
    let payload_json =
        serde_json::to_string(&report).map_err(|error| DbErr::Custom(format!("Serialize snapshot: {error}")))?;
    let snapshot_model = ActiveModel {
        year: Set(year),
        timezone_offset_seconds: Set(offset.local_minus_utc()),
        last_event_id: Set(last_event_id),
        frozen_at: Set(frozen_at),
        payload_json: Set(payload_json),
    };
    let update_columns = [Column::TimezoneOffsetSeconds, Column::LastEventId, Column::FrozenAt, Column::PayloadJson];
    Entity::insert(snapshot_model)
        .on_conflict(OnConflict::column(Column::Year).update_columns(update_columns).to_owned())
        .exec(&transaction)
        .await?;
    transaction.commit().await?;
    Ok(report)
}

pub async fn load_available_years(database: &DatabaseConnection, offset: FixedOffset) -> Result<Vec<i32>, DbErr> {
    let (frozen_years, compensated_ids) =
        tokio::try_join!(load_frozen_years(database), load_compensated_event_ids(database))?;
    load_available_years_with_compensated(database, &frozen_years, &compensated_ids, current_local_year(offset), offset)
        .await
}

pub async fn load_all_events<C: ConnectionTrait>(database: &C) -> Result<Vec<consumption_events::Model>, DbErr> {
    consumption_events::Entity::find().order_by_asc(consumption_events::Column::Id).all(database).await
}
