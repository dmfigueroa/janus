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

async fn load_available_years_with_compensated<C: ConnectionTrait>(
    database: &C,
    frozen_years: &[i32],
    compensated_ids: &HashSet<i64>,
    current_year: i32,
    offset: FixedOffset,
) -> Result<Vec<i32>, DbErr> {
    use consumption_events::{Column, Entity};
    let event_dates: Vec<(i64, Option<String>)> = Entity::find()
        .select_only()
        .columns([Column::Id, Column::OccurredAt])
        .filter(Column::OccurredAt.is_not_null())
        .into_tuple()
        .all(database)
        .await?;
    let mut years: BTreeSet<i32> = std::iter::once(current_year).chain(frozen_years.iter().copied()).collect();
    for (event_id, occurred_at) in &event_dates {
        if !compensated_ids.contains(event_id)
            && let Some(timestamp) = occurred_at.as_deref().and_then(parse_utc_timestamp)
        {
            years.insert(local_date(timestamp, offset).year());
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
    query.order_by_asc(Column::Id).all(database).await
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
) -> Result<LoadedWrapped, DbErr> {
    let current_year = current_local_year(offset);
    if year < current_year
        && let Some(report) = load_frozen_snapshot(database, year, offset).await?
    {
        let available_years =
            if scope == WrappedLoadScope::Full { load_available_years(database, offset).await? } else { Vec::new() };
        return Ok(LoadedWrapped { report, available_years, can_freeze: false });
    }
    let compensated_ids = load_compensated_event_ids(database).await?;
    let load_years = async {
        if scope == WrappedLoadScope::Full {
            let frozen_years = load_frozen_years(database).await?;
            load_available_years_with_compensated(database, &frozen_years, &compensated_ids, current_year, offset).await
        } else {
            Ok(Vec::new())
        }
    };
    let (available_years, report) = tokio::try_join!(
        load_years,
        project_year_from_database(database, &compensated_ids, year, offset, WrappedOrigin::Live, scope),
    )?;
    Ok(LoadedWrapped { report, available_years, can_freeze: year < current_year })
}

pub async fn load_wrapped_year(
    database: &DatabaseConnection,
    year: i32,
    offset: FixedOffset,
) -> Result<LoadedWrapped, DbErr> {
    load_wrapped_year_for_scope(database, year, offset, WrappedLoadScope::Full).await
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
