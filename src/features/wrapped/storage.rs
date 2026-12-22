//! SQLite reads and materialized annual snapshot storage for year-in-review.

use super::events::{canonical_work_key, now_rfc3339};
use super::model::{WrappedOrigin, WrappedReport};
use super::project::{
    CompensationEvent, local_date, parse_utc_timestamp, project_year_with_compensated, resolve_compensated_event_ids,
};
use crate::database::entities::{
    annual_wrapped_snapshots, consumption_event_type::ConsumptionEventType as EventType, consumption_events,
    media_type::MediaType, watchlist_items,
};
use crate::features::watchlists::storage::immediate;
use chrono::{Datelike, FixedOffset, Local, NaiveDate};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, DbErr, EntityTrait, FromQueryResult, QueryFilter, QueryOrder,
    QuerySelect, Set, TransactionTrait,
    sea_query::{Alias, Expr, ExprTrait, OnConflict, Query},
};
use std::collections::{BTreeSet, HashSet};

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

fn year_query_bounds(year: i32) -> (String, String) {
    // +/-3 day buffer covers max stored RFC3339 offset (+/-14h) combined with viewer offset (-12h..+14h).
    (format!("{:04}-12-29", year - 1), format!("{:04}-01-04", year + 1))
}

pub async fn load_wrapped_cache_version<C: ConnectionTrait>(database: &C) -> Result<i64, DbErr> {
    let query = Query::select()
        .column(Alias::new("version"))
        .from(Alias::new("wrapped_cache_meta"))
        .and_where(Expr::col(Alias::new("id")).eq(1))
        .to_owned();
    Ok(database.query_one(&query).await?.and_then(|row| row.try_get_by_index::<i64>(0).ok()).unwrap_or(0))
}

async fn load_frozen_years<C: ConnectionTrait>(database: &C) -> Result<Vec<i32>, DbErr> {
    use annual_wrapped_snapshots::{Column, Entity};
    Entity::find().select_only().column(Column::Year).order_by_desc(Column::Year).into_tuple().all(database).await
}

#[derive(FromQueryResult)]
struct EventMetadataRow {
    id: i64,
    event_type: EventType,
    occurred_at: Option<String>,
    compensates_event_id: Option<i64>,
    watchlist_id: i64,
    item_id: Option<i64>,
    canonical_work_key: Option<String>,
}

struct EventHistoryIndex {
    compensated_ids: HashSet<i64>,
    available_years: Vec<i32>,
    last_event_id: i64,
}

async fn load_event_history_index<C: ConnectionTrait>(
    database: &C,
    frozen_years: &[i32],
    current_year: i32,
    offset: FixedOffset,
) -> Result<EventHistoryIndex, DbErr> {
    use consumption_events::{Column, Entity};
    let rows = Entity::find()
        .select_only()
        .columns([
            Column::Id,
            Column::EventType,
            Column::OccurredAt,
            Column::CompensatesEventId,
            Column::WatchlistId,
            Column::ItemId,
            Column::CanonicalWorkKey,
        ])
        .order_by_asc(Column::Id)
        .into_model::<EventMetadataRow>()
        .all(database)
        .await?;
    let last_event_id = rows.last().map_or(0, |row| row.id);
    let compensated_ids = resolve_compensated_event_ids(rows.iter().map(|row| CompensationEvent {
        id: row.id,
        event_type: row.event_type,
        compensates_event_id: row.compensates_event_id,
        watchlist_id: row.watchlist_id,
        item_id: row.item_id,
        canonical_work_key: row.canonical_work_key.as_deref(),
    }));
    let mut years: BTreeSet<i32> = std::iter::once(current_year).chain(frozen_years.iter().copied()).collect();
    for row in &rows {
        if !compensated_ids.contains(&row.id)
            && let Some(timestamp) = row.occurred_at.as_deref().and_then(parse_utc_timestamp)
        {
            years.insert(local_date(timestamp, offset).year());
        }
    }
    Ok(EventHistoryIndex { compensated_ids, available_years: years.into_iter().rev().collect(), last_event_id })
}

async fn load_year_events<C: ConnectionTrait>(
    database: &C,
    year: i32,
) -> Result<Vec<consumption_events::Model>, DbErr> {
    use consumption_events::{Column, Entity};
    let (start_bound, end_bound) = year_query_bounds(year);
    Entity::find()
        .filter(Column::OccurredAt.gte(start_bound))
        .filter(Column::OccurredAt.lt(end_bound))
        .order_by_asc(Column::Id)
        .all(database)
        .await
}

#[derive(FromQueryResult)]
struct IntakeRow {
    source: String,
    media_type: MediaType,
    tmdb_id: String,
    title: String,
    parent_title: Option<String>,
    added_at: String,
}

async fn load_year_intake<C: ConnectionTrait>(database: &C, year: i32) -> Result<Vec<(String, String)>, DbErr> {
    use watchlist_items::{Column, Entity};
    let (start_bound, end_bound) = year_query_bounds(year);
    let rows = Entity::find()
        .select_only()
        .columns([
            Column::Source,
            Column::MediaType,
            Column::TmdbId,
            Column::Title,
            Column::ParentTitle,
            Column::AddedAt,
        ])
        .filter(Column::AddedAt.gte(start_bound))
        .filter(Column::AddedAt.lt(end_bound))
        .into_model::<IntakeRow>()
        .all(database)
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let work_key =
                canonical_work_key(&row.source, row.media_type, &row.tmdb_id, &row.title, row.parent_title.as_deref());
            (work_key, row.added_at)
        })
        .collect())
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
) -> Result<WrappedReport, DbErr> {
    let (events, intake_works, completed_parents) = tokio::try_join!(
        load_year_events(database, year),
        load_year_intake(database, year),
        load_completed_parents(database),
    )?;
    Ok(project_year_with_compensated(&events, compensated_ids, &intake_works, &completed_parents, year, offset, origin))
}

pub async fn load_wrapped_year(
    database: &DatabaseConnection,
    year: i32,
    offset: FixedOffset,
) -> Result<LoadedWrapped, DbErr> {
    let current_year = current_local_year(offset);
    let frozen_years = load_frozen_years(database).await?;
    let history = load_event_history_index(database, &frozen_years, current_year, offset).await?;
    if year < current_year
        && let Some(snapshot) = annual_wrapped_snapshots::Entity::find_by_id(year).one(database).await?
        && snapshot.timezone_offset_seconds == offset.local_minus_utc()
        && let Ok(mut report) = serde_json::from_str::<WrappedReport>(&snapshot.payload_json)
    {
        report.origin = WrappedOrigin::Frozen { frozen_at: snapshot.frozen_at };
        return Ok(LoadedWrapped { report, available_years: history.available_years, can_freeze: false });
    }
    let report =
        project_year_from_database(database, &history.compensated_ids, year, offset, WrappedOrigin::Live).await?;
    Ok(LoadedWrapped { report, available_years: history.available_years, can_freeze: year < current_year })
}

pub async fn freeze_wrapped_year(
    database: &DatabaseConnection,
    year: i32,
    offset: FixedOffset,
) -> Result<WrappedReport, DbErr> {
    use annual_wrapped_snapshots::{ActiveModel, Column, Entity};
    let transaction = database.begin_with_options(immediate()).await?;
    let history = load_event_history_index(&transaction, &[], year, offset).await?;
    let frozen_at = now_rfc3339();
    let report = project_year_from_database(
        &transaction,
        &history.compensated_ids,
        year,
        offset,
        WrappedOrigin::Frozen { frozen_at: frozen_at.clone() },
    )
    .await?;
    let payload_json =
        serde_json::to_string(&report).map_err(|error| DbErr::Custom(format!("Serialize snapshot: {error}")))?;
    let snapshot_model = ActiveModel {
        year: Set(year),
        timezone_offset_seconds: Set(offset.local_minus_utc()),
        last_event_id: Set(history.last_event_id),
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
    let frozen_years = load_frozen_years(database).await?;
    let history = load_event_history_index(database, &frozen_years, current_local_year(offset), offset).await?;
    Ok(history.available_years)
}

pub async fn load_all_events<C: ConnectionTrait>(database: &C) -> Result<Vec<consumption_events::Model>, DbErr> {
    consumption_events::Entity::find().order_by_asc(consumption_events::Column::Id).all(database).await
}
