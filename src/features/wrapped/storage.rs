//! SQLite reads and materialized annual snapshot storage for year-in-review.

use super::cache::{lookup_cached, store_cached};
use super::events::now_rfc3339;
use super::model::{WrappedOrigin, WrappedReport};
use super::project::{
    CompensationEvent, ProjectedEvent, collect_watched_parent_keys, local_date, parse_utc_timestamp,
    project_year_from_projected, resolve_compensated_event_ids,
};
use crate::database::entities::{
    annual_wrapped_snapshots, consumption_event_type::ConsumptionEventType as EventType, consumption_events,
    media_type::MediaType, watchlist_items,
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
    sync::Arc,
};

const CANONICAL_WORK_SQL: &str = "(CASE WHEN trim(tmdb_id) != '' \
    THEN lower(trim(source)) || ':' || media_type || ':' || trim(tmdb_id) \
    ELSE lower(trim(source)) || ':' || media_type || ':' || lower(trim(COALESCE(parent_title, ''))) || ':' || lower(trim(title)) END)";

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
    include_orphan_intake_flag: bool,
) -> Result<Vec<ProjectedEvent>, DbErr> {
    let (start_bound, end_bound) = year_query_bounds(year);
    let type_filter = if watched_only {
        "ce.event_type = 'item_watched'"
    } else {
        "ce.event_type NOT IN ('item_unwatched', 'watchlist_skip_undone', 'watchlist_uncompleted')"
    };
    let orphan_expr = if include_orphan_intake_flag {
        "(CASE WHEN ce.event_type = 'item_watched' \
            AND ce.item_added_at >= ?1 AND ce.item_added_at < ?2 \
            AND (ce.item_id IS NULL OR NOT EXISTS (\
                SELECT 1 FROM watchlist_items wi \
                WHERE wi.id = ce.item_id AND wi.added_at = ce.item_added_at \
                  AND (ce.canonical_work_key IS NULL OR \
                      (CASE WHEN trim(wi.tmdb_id) != '' \
                            THEN lower(trim(wi.source)) || ':' || wi.media_type || ':' || trim(wi.tmdb_id) \
                            ELSE lower(trim(wi.source)) || ':' || wi.media_type || ':' || lower(trim(COALESCE(wi.parent_title, ''))) || ':' || lower(trim(wi.title)) END) \
                      = ce.canonical_work_key)\
            )) THEN 1 ELSE 0 END)"
    } else {
        "0"
    };
    let sql = format!(
        "SELECT ce.id, ce.event_type, ce.occurred_at, ce.watchlist_id, ce.watchlist_name, \
                ce.canonical_work_key, ce.media_type, ce.title, ce.parent_id, ce.parent_title, \
                ce.season, ce.episode, ce.poster_path, ce.release_date, ce.runtime, \
                ce.item_added_at, ce.watchlist_total_items, {orphan_expr} \
         FROM consumption_events ce \
         WHERE ce.occurred_at >= ?1 AND ce.occurred_at < ?2 AND {type_filter}"
    );
    let statement = Statement::from_sql_and_values(DbBackend::Sqlite, sql, [start_bound.into(), end_bound.into()]);
    let rows = database.query_all_raw(statement).await?;
    let mut events = Vec::with_capacity(rows.len());
    for row in rows {
        let raw_type: String = row.try_get_by_index(1)?;
        let Some(event_type) = parse_event_type(&raw_type) else {
            continue;
        };
        let raw_media: Option<String> = row.try_get_by_index(6)?;
        let media_type = raw_media.as_deref().and_then(MediaType::parse);
        let orphan_flag: i64 = row.try_get_by_index(17)?;
        events.push(ProjectedEvent {
            id: row.try_get_by_index(0)?,
            event_type,
            occurred_at: row.try_get_by_index(2)?,
            watchlist_id: row.try_get_by_index(3)?,
            watchlist_name: row.try_get_by_index(4)?,
            canonical_work_key: row.try_get_by_index(5)?,
            media_type,
            title: row.try_get_by_index(7)?,
            parent_id: row.try_get_by_index(8)?,
            parent_title: row.try_get_by_index(9)?,
            season: row.try_get_by_index(10)?,
            episode: row.try_get_by_index(11)?,
            poster_path: row.try_get_by_index(12)?,
            release_date: row.try_get_by_index(13)?,
            runtime: row.try_get_by_index(14)?,
            item_added_at: row.try_get_by_index(15)?,
            watchlist_total_items: row.try_get_by_index(16)?,
            is_orphan_intake: orphan_flag != 0,
        });
    }
    events.sort_unstable_by_key(|event| event.id);
    Ok(events)
}

fn parse_event_type(raw: &str) -> Option<EventType> {
    match raw {
        "item_watched" => Some(EventType::ItemWatched),
        "item_unwatched" => Some(EventType::ItemUnwatched),
        "watchlist_skipped" => Some(EventType::WatchlistSkipped),
        "watchlist_skip_undone" => Some(EventType::WatchlistSkipUndone),
        "watchlist_paused" => Some(EventType::WatchlistPaused),
        "watchlist_resumed" => Some(EventType::WatchlistResumed),
        "watchlist_completed" => Some(EventType::WatchlistCompleted),
        "watchlist_uncompleted" => Some(EventType::WatchlistUncompleted),
        _ => None,
    }
}

async fn canonical_key_exists_in_year<C: ConnectionTrait>(
    database: &C,
    year_prefix: &str,
    canonical_key: &str,
    interior_only: Option<(&str, &str)>,
) -> Result<bool, DbErr> {
    let statement = if let Some((interior_start, interior_end)) = interior_only {
        Statement::from_sql_and_values(
            DbBackend::Sqlite,
            format!(
                "SELECT 1 FROM watchlist_items \
                 WHERE substr(added_at, 1, 4) = ?1 AND {CANONICAL_WORK_SQL} = ?2 \
                   AND added_at >= ?3 AND added_at < ?4 LIMIT 1"
            ),
            [year_prefix.into(), canonical_key.into(), interior_start.into(), interior_end.into()],
        )
    } else {
        Statement::from_sql_and_values(
            DbBackend::Sqlite,
            format!(
                "SELECT 1 FROM watchlist_items \
                 WHERE substr(added_at, 1, 4) = ?1 AND {CANONICAL_WORK_SQL} = ?2 LIMIT 1"
            ),
            [year_prefix.into(), canonical_key.into()],
        )
    };
    Ok(database.query_one_raw(statement).await?.is_some())
}

async fn load_year_intake_count<C: ConnectionTrait>(
    database: &C,
    year: i32,
    offset: FixedOffset,
    orphan_intake_keys: &HashSet<String>,
) -> Result<usize, DbErr> {
    let year_prefix = format!("{year:04}");
    let (start_bound, end_bound) = year_query_bounds(year);
    let interior_start = format!("{year:04}-01-04");
    let interior_end = format!("{year:04}-12-29");

    // Hits idx_watchlist_items_added_year_canonical with zero temp B-tree for DISTINCT.
    let count_stmt = Statement::from_sql_and_values(
        DbBackend::Sqlite,
        format!("SELECT COUNT(DISTINCT {CANONICAL_WORK_SQL}) FROM watchlist_items WHERE substr(added_at, 1, 4) = ?1"),
        [year_prefix.clone().into()],
    );
    let boundary_stmt = Statement::from_sql_and_values(
        DbBackend::Sqlite,
        format!(
            "SELECT {CANONICAL_WORK_SQL}, added_at FROM watchlist_items \
             WHERE (added_at >= ?1 AND added_at < ?2) OR (added_at >= ?3 AND added_at < ?4)"
        ),
        [start_bound.into(), interior_start.clone().into(), interior_end.clone().into(), end_bound.into()],
    );
    let (count_row, boundary_rows) =
        tokio::try_join!(database.query_one_raw(count_stmt), database.query_all_raw(boundary_stmt))?;
    let mut intake_count = count_row.and_then(|row| row.try_get_by_index::<i64>(0).ok()).unwrap_or(0) as isize;

    let mut boundary_in_year: HashSet<String> = HashSet::new();
    let mut boundary_utc_year_keys: HashSet<String> = HashSet::new();
    let mut boundary_other_year_in_local: HashSet<String> = HashSet::new();
    for row in boundary_rows {
        let key: String = row.try_get_by_index(0)?;
        let added_at: String = row.try_get_by_index(1)?;
        let is_utc_prefix = added_at.get(0..4) == Some(year_prefix.as_str());
        let is_local_year =
            parse_utc_timestamp(&added_at).is_some_and(|timestamp| local_date(timestamp, offset).year() == year);
        if is_local_year {
            boundary_in_year.insert(key.clone());
            if !is_utc_prefix {
                boundary_other_year_in_local.insert(key);
            }
        } else if is_utc_prefix {
            boundary_utc_year_keys.insert(key);
        }
    }

    let mut excluded_utc_keys: HashSet<String> = HashSet::new();
    for key in boundary_utc_year_keys {
        if boundary_in_year.contains(&key) {
            continue;
        }
        if !canonical_key_exists_in_year(database, &year_prefix, &key, Some((&interior_start, &interior_end))).await? {
            intake_count -= 1;
            excluded_utc_keys.insert(key);
        }
    }
    for key in boundary_other_year_in_local {
        if !canonical_key_exists_in_year(database, &year_prefix, &key, None).await? {
            intake_count += 1;
        }
    }
    for key in orphan_intake_keys {
        if boundary_in_year.contains(key) {
            continue;
        }
        if excluded_utc_keys.contains(key) || !canonical_key_exists_in_year(database, &year_prefix, key, None).await? {
            intake_count += 1;
        }
    }
    Ok(intake_count.max(0) as usize)
}

async fn load_completed_parents_for<C: ConnectionTrait>(
    database: &C,
    watched_parents: &HashSet<(String, MediaType)>,
) -> Result<HashSet<(String, MediaType)>, DbErr> {
    if watched_parents.is_empty() {
        return Ok(HashSet::new());
    }
    let active_media: Vec<&'static str> =
        watched_parents.iter().map(|(_, media)| media.as_str()).collect::<HashSet<_>>().into_iter().collect();
    let parent_key_expression = Expr::cust("lower(COALESCE(NULLIF(trim(parent_id), ''), trim(parent_title)))");
    let query = Query::select()
        .expr_as(parent_key_expression.clone(), Alias::new("parent_key"))
        .column(watchlist_items::Column::MediaType)
        .from(watchlist_items::Entity)
        .and_where(Expr::col(watchlist_items::Column::MediaType).is_in(active_media))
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
            let pair = (parent_key, media_type);
            watched_parents.contains(&pair).then_some(pair)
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
    let need_intake = scope == WrappedLoadScope::Full;
    let events = load_year_events(database, year, watched_only, need_intake).await?;
    let (watched_parents, orphan_intake) = if scope == WrappedLoadScope::WallChunk {
        (HashSet::new(), HashSet::new())
    } else {
        collect_watched_parent_keys(&events, compensated_ids, year, offset)
    };
    let load_intake = async {
        if need_intake { load_year_intake_count(database, year, offset, &orphan_intake).await } else { Ok(0) }
    };
    let load_parents = async {
        if scope == WrappedLoadScope::WallChunk {
            Ok(HashSet::new())
        } else {
            load_completed_parents_for(database, &watched_parents).await
        }
    };
    let (intake_count, completed_parents) = tokio::try_join!(load_intake, load_parents)?;
    Ok(project_year_from_projected(events, compensated_ids, intake_count, &completed_parents, year, offset, origin))
}

pub(crate) async fn load_wrapped_year_for_scope(
    database: &DatabaseConnection,
    year: i32,
    offset: FixedOffset,
    scope: WrappedLoadScope,
) -> Result<Arc<LoadedWrapped>, DbErr> {
    let current_year = current_local_year(offset);
    let (cached_hit, cache_context) = lookup_cached(database, year, offset.local_minus_utc(), current_year).await?;
    if let Some(hit) = cached_hit {
        return Ok(hit);
    }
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
    if let Some((key, version)) = cache_context {
        store_cached(key, version, Arc::clone(&loaded));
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
