//! SQLite reads and materialized annual snapshot storage for year-in-review.

use super::events::{canonical_work_key, now_rfc3339};
use super::model::{WrappedOrigin, WrappedReport};
use super::project::{compensated_ids_from, local_date, parse_utc_timestamp, project_year_with_compensated};
use crate::database::entities::{
    annual_wrapped_snapshots, consumption_event_type::ConsumptionEventType as EventType, consumption_events,
    media_type::MediaType, watchlist_items,
};
use crate::features::watchlists::storage::immediate;
use chrono::{Datelike, FixedOffset, Local, NaiveDate};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, DbErr, EntityTrait, QueryFilter, QueryOrder, QuerySelect, Set,
    TransactionTrait,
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

fn year_bounds(year: i32) -> (String, String) {
    // +/-3 day buffer covers max stored RFC3339 offset (+/-14h) combined with viewer offset (-12h..+14h).
    (format!("{:04}-12-29", year - 1), format!("{:04}-01-04", year + 1))
}

pub async fn wrapped_cache_version<C: ConnectionTrait>(db: &C) -> Result<i64, DbErr> {
    let query = Query::select()
        .column(Alias::new("version"))
        .from(Alias::new("wrapped_cache_meta"))
        .and_where(Expr::col(Alias::new("id")).eq(1))
        .to_owned();
    Ok(db.query_one(&query).await?.and_then(|r| r.try_get_by_index::<i64>(0).ok()).unwrap_or(0))
}

async fn frozen_years<C: ConnectionTrait>(db: &C) -> Result<Vec<i32>, DbErr> {
    use annual_wrapped_snapshots::{Column, Entity};
    Entity::find().select_only().column(Column::Year).order_by_desc(Column::Year).into_tuple().all(db).await
}

type EventMeta = (i64, EventType, Option<String>, Option<i64>, i64, Option<i64>, Option<String>);

async fn load_event_meta<C: ConnectionTrait>(
    db: &C,
    frozen: &[i32],
    current_year: i32,
    offset: FixedOffset,
) -> Result<(HashSet<i64>, Vec<i32>, i64), DbErr> {
    use consumption_events::{Column as C, Entity};
    let rows: Vec<EventMeta> = Entity::find()
        .select_only()
        .columns([
            C::Id,
            C::EventType,
            C::OccurredAt,
            C::CompensatesEventId,
            C::WatchlistId,
            C::ItemId,
            C::CanonicalWorkKey,
        ])
        .order_by_asc(C::Id)
        .into_tuple()
        .all(db)
        .await?;
    let last_id = rows.last().map_or(0, |r| r.0);
    let comp = compensated_ids_from(rows.iter().map(|r| (r.0, r.1, r.3, r.4, r.5, r.6.as_deref())));
    let mut years: BTreeSet<i32> = std::iter::once(current_year).chain(frozen.iter().copied()).collect();
    for (id, _, occurred_at, ..) in &rows {
        if !comp.contains(id)
            && let Some(ts) = occurred_at.as_deref().and_then(parse_utc_timestamp)
        {
            years.insert(local_date(ts, offset).year());
        }
    }
    Ok((comp, years.into_iter().rev().collect(), last_id))
}

async fn load_year_events<C: ConnectionTrait>(db: &C, year: i32) -> Result<Vec<consumption_events::Model>, DbErr> {
    use consumption_events::{Column as C, Entity};
    let (start, end) = year_bounds(year);
    Entity::find().filter(C::OccurredAt.gte(start)).filter(C::OccurredAt.lt(end)).order_by_asc(C::Id).all(db).await
}

async fn load_year_intake<C: ConnectionTrait>(db: &C, year: i32) -> Result<Vec<(String, String)>, DbErr> {
    use watchlist_items::{Column as C, Entity};
    let (start, end) = year_bounds(year);
    let rows: Vec<(String, MediaType, String, String, Option<String>, String)> = Entity::find()
        .select_only()
        .columns([C::Source, C::MediaType, C::TmdbId, C::Title, C::ParentTitle, C::AddedAt])
        .filter(C::AddedAt.gte(start))
        .filter(C::AddedAt.lt(end))
        .into_tuple()
        .all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|(src, media, ext, title, parent, added)| {
            (canonical_work_key(&src, media, &ext, &title, parent.as_deref()), added)
        })
        .collect())
}

async fn load_completed_parents<C: ConnectionTrait>(db: &C) -> Result<HashSet<(String, MediaType)>, DbErr> {
    let pkey = Expr::cust("lower(COALESCE(NULLIF(trim(parent_id), ''), trim(parent_title)))");
    let query = Query::select()
        .expr_as(pkey.clone(), Alias::new("parent_key"))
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
        .add_group_by([pkey])
        .and_having(Expr::cust("COUNT(*) > 0 AND SUM(CASE WHEN is_watched != 0 THEN 1 ELSE 0 END) = COUNT(*)"))
        .to_owned();
    Ok(db
        .query_all(&query)
        .await?
        .into_iter()
        .filter_map(|row| {
            Some((row.try_get_by_index::<String>(0).ok()?, MediaType::parse(&row.try_get_by_index::<String>(1).ok()?)?))
        })
        .collect())
}

async fn project_from_db<C: ConnectionTrait>(
    db: &C,
    compensated: &HashSet<i64>,
    year: i32,
    offset: FixedOffset,
    origin: WrappedOrigin,
) -> Result<WrappedReport, DbErr> {
    let (events, intake, parents) =
        tokio::try_join!(load_year_events(db, year), load_year_intake(db, year), load_completed_parents(db))?;
    Ok(project_year_with_compensated(&events, compensated, &intake, &parents, year, offset, origin))
}

pub async fn load_wrapped_year(
    db: &DatabaseConnection,
    year: i32,
    offset: FixedOffset,
) -> Result<LoadedWrapped, DbErr> {
    let current = current_local_year(offset);
    let frozen = frozen_years(db).await?;
    let (comp, years, _) = load_event_meta(db, &frozen, current, offset).await?;
    if year < current
        && let Some(snap) = annual_wrapped_snapshots::Entity::find_by_id(year).one(db).await?
        && snap.timezone_offset_seconds == offset.local_minus_utc()
        && let Ok(mut report) = serde_json::from_str::<WrappedReport>(&snap.payload_json)
    {
        report.origin = WrappedOrigin::Frozen { frozen_at: snap.frozen_at };
        return Ok(LoadedWrapped { report, available_years: years, can_freeze: false });
    }
    let report = project_from_db(db, &comp, year, offset, WrappedOrigin::Live).await?;
    Ok(LoadedWrapped { report, available_years: years, can_freeze: year < current })
}

pub async fn freeze_wrapped_year(
    db: &DatabaseConnection,
    year: i32,
    offset: FixedOffset,
) -> Result<WrappedReport, DbErr> {
    use annual_wrapped_snapshots::{ActiveModel, Column as C, Entity};
    let transaction = db.begin_with_options(immediate()).await?;
    let (comp, _, last_id) = load_event_meta(&transaction, &[], year, offset).await?;
    let frozen_at = now_rfc3339();
    let report =
        project_from_db(&transaction, &comp, year, offset, WrappedOrigin::Frozen { frozen_at: frozen_at.clone() })
            .await?;
    let json = serde_json::to_string(&report).map_err(|e| DbErr::Custom(format!("Serialize snapshot: {e}")))?;
    let model = ActiveModel {
        year: Set(year),
        timezone_offset_seconds: Set(offset.local_minus_utc()),
        last_event_id: Set(last_id),
        frozen_at: Set(frozen_at),
        payload_json: Set(json),
    };
    let cols = [C::TimezoneOffsetSeconds, C::LastEventId, C::FrozenAt, C::PayloadJson];
    Entity::insert(model)
        .on_conflict(OnConflict::column(C::Year).update_columns(cols).to_owned())
        .exec(&transaction)
        .await?;
    transaction.commit().await?;
    Ok(report)
}

pub async fn load_available_years(db: &DatabaseConnection, offset: FixedOffset) -> Result<Vec<i32>, DbErr> {
    let frozen = frozen_years(db).await?;
    Ok(load_event_meta(db, &frozen, current_local_year(offset), offset).await?.1)
}

pub async fn load_all_events<C: ConnectionTrait>(db: &C) -> Result<Vec<consumption_events::Model>, DbErr> {
    consumption_events::Entity::find().order_by_asc(consumption_events::Column::Id).all(db).await
}
