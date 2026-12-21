//! SQLite reads and materialized annual snapshot storage for year-in-review.

use super::events::{canonical_work_key, now_rfc3339};
use super::model::{CompletedParentRef, IntakeWork, WrappedOrigin, WrappedReport};
use super::project::{available_years, project_year};
use crate::database::entities::{annual_wrapped_snapshots, consumption_events, media_type::MediaType, watchlist_items};
use crate::features::watchlists::storage::immediate;
use chrono::{Datelike, FixedOffset, Local};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, DbErr, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
    TransactionTrait,
    sea_query::{Expr, Func, OnConflict, Query},
};

pub fn local_timezone_offset() -> FixedOffset {
    *Local::now().offset()
}

pub fn current_local_year(offset: FixedOffset) -> i32 {
    chrono::Utc::now().with_timezone(&offset).year()
}

#[derive(Clone, Debug)]
pub struct LoadedWrapped {
    pub report: WrappedReport,
    pub available_years: Vec<i32>,
    pub can_freeze: bool,
}

pub async fn load_wrapped_year(
    database: &DatabaseConnection,
    year: i32,
    offset: FixedOffset,
) -> Result<LoadedWrapped, DbErr> {
    let current_year = current_local_year(offset);
    let frozen_years = load_frozen_years(database).await?;
    let events = load_all_events(database).await?;
    let years = available_years(&events, &frozen_years, current_year, offset);
    let can_freeze = year < current_year;

    if year < current_year
        && let Some(snapshot) = load_frozen_snapshot(database, year).await?
        && snapshot.timezone_offset_seconds == offset.local_minus_utc()
        && let Ok(mut report) = serde_json::from_str::<WrappedReport>(&snapshot.payload_json)
    {
        report.origin = WrappedOrigin::Frozen { frozen_at: snapshot.frozen_at };
        return Ok(LoadedWrapped { report, available_years: years, can_freeze: false });
    }

    let intake = load_intake_works(database).await?;
    let completed_parents = load_completed_parents(database).await?;
    let report = project_year(&events, &intake, &completed_parents, year, offset, WrappedOrigin::Live);
    Ok(LoadedWrapped { report, available_years: years, can_freeze })
}

pub async fn freeze_wrapped_year(
    database: &DatabaseConnection,
    year: i32,
    offset: FixedOffset,
) -> Result<WrappedReport, DbErr> {
    let transaction = database.begin_with_options(immediate()).await?;
    let events = load_all_events(&transaction).await?;
    let intake = load_intake_works(&transaction).await?;
    let completed_parents = load_completed_parents(&transaction).await?;
    let last_event_id = events.last().map_or(0, |event| event.id);
    let frozen_at = now_rfc3339();
    let report = project_year(
        &events,
        &intake,
        &completed_parents,
        year,
        offset,
        WrappedOrigin::Frozen { frozen_at: frozen_at.clone() },
    );
    let payload_json = serde_json::to_string(&report)
        .map_err(|error| DbErr::Custom(format!("Failed to serialize wrapped snapshot: {error}")))?;
    upsert_frozen_snapshot(&transaction, year, offset.local_minus_utc(), last_event_id, &frozen_at, &payload_json)
        .await?;
    transaction.commit().await?;
    Ok(report)
}

pub async fn load_available_years(database: &DatabaseConnection, offset: FixedOffset) -> Result<Vec<i32>, DbErr> {
    let current_year = current_local_year(offset);
    let frozen_years = load_frozen_years(database).await?;
    let events = load_all_events(database).await?;
    Ok(available_years(&events, &frozen_years, current_year, offset))
}

pub async fn load_all_events<C: ConnectionTrait>(database: &C) -> Result<Vec<consumption_events::Model>, DbErr> {
    consumption_events::Entity::find().order_by_asc(consumption_events::Column::Id).all(database).await
}

async fn load_frozen_snapshot<C: ConnectionTrait>(
    database: &C,
    year: i32,
) -> Result<Option<annual_wrapped_snapshots::Model>, DbErr> {
    annual_wrapped_snapshots::Entity::find_by_id(year).one(database).await
}

async fn load_frozen_years<C: ConnectionTrait>(database: &C) -> Result<Vec<i32>, DbErr> {
    annual_wrapped_snapshots::Entity::find()
        .select_only()
        .column(annual_wrapped_snapshots::Column::Year)
        .order_by_desc(annual_wrapped_snapshots::Column::Year)
        .into_tuple::<i32>()
        .all(database)
        .await
}

async fn upsert_frozen_snapshot<C: ConnectionTrait>(
    transaction: &C,
    year: i32,
    timezone_offset_seconds: i32,
    last_event_id: i64,
    frozen_at: &str,
    payload_json: &str,
) -> Result<(), DbErr> {
    use annual_wrapped_snapshots::{Column, Entity};
    let mut insert = Query::insert();
    insert
        .into_table(Entity)
        .columns([
            Column::Year,
            Column::TimezoneOffsetSeconds,
            Column::LastEventId,
            Column::FrozenAt,
            Column::PayloadJson,
        ])
        .values([
            Expr::val(year),
            Expr::val(timezone_offset_seconds),
            Expr::val(last_event_id),
            Expr::val(frozen_at),
            Expr::val(payload_json),
        ])
        .map_err(|error| DbErr::Custom(error.to_string()))?
        .on_conflict(
            OnConflict::column(Column::Year)
                .update_columns([
                    Column::TimezoneOffsetSeconds,
                    Column::LastEventId,
                    Column::FrozenAt,
                    Column::PayloadJson,
                ])
                .to_owned(),
        );
    transaction.execute(&insert).await?;
    Ok(())
}

async fn load_intake_works<C: ConnectionTrait>(database: &C) -> Result<Vec<IntakeWork>, DbErr> {
    use watchlist_items::Column;
    let rows: Vec<(String, MediaType, String, String, Option<String>, String)> = watchlist_items::Entity::find()
        .select_only()
        .columns([
            Column::Source,
            Column::MediaType,
            Column::TmdbId,
            Column::Title,
            Column::ParentTitle,
            Column::AddedAt,
        ])
        .into_tuple()
        .all(database)
        .await?;
    Ok(rows
        .into_iter()
        .map(|(source, media_type, external_id, title, parent_title, added_at)| IntakeWork {
            canonical_work_key: canonical_work_key(&source, media_type, &external_id, &title, parent_title.as_deref()),
            media_type,
            added_at,
        })
        .collect())
}

type CompletedParentRow = (Option<String>, Option<String>, MediaType, i64, i64);

async fn load_completed_parents<C: ConnectionTrait>(database: &C) -> Result<Vec<CompletedParentRef>, DbErr> {
    use watchlist_items::Column;
    let watched_case = Expr::case(Expr::col(Column::IsWatched), 1).finally(0);
    let rows: Vec<CompletedParentRow> = watchlist_items::Entity::find()
        .select_only()
        .columns([Column::ParentId, Column::ParentTitle, Column::MediaType])
        .column_as(Column::Id.count(), "total")
        .expr_as(Func::coalesce([Expr::from(Func::sum(watched_case)), Expr::val(0)]), "watched")
        .filter(Column::MediaType.is_in([MediaType::Episode, MediaType::Anime, MediaType::Comic, MediaType::Manga]))
        .filter(Column::ParentTitle.is_not_null())
        .group_by(Column::WatchlistId)
        .group_by(Column::ParentId)
        .group_by(Column::ParentTitle)
        .group_by(Column::MediaType)
        .into_tuple()
        .all(database)
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(parent_id, parent_title, media_type, total, watched)| {
            if total <= 0 || watched != total {
                return None;
            }
            let title = parent_title?.trim().to_owned();
            if title.is_empty() {
                return None;
            }
            let key = parent_id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| title.to_ascii_lowercase());
            Some(CompletedParentRef { parent_key: key, media_type, parent_title: title, total_items: total as usize })
        })
        .collect())
}
