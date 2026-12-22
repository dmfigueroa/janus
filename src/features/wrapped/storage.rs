//! SQLite reads and materialized annual snapshot storage for year-in-review.

use super::events::{canonical_work_key, now_rfc3339};
use super::model::{WrappedOrigin, WrappedReport};
use super::project::{local_date, parse_utc_timestamp, project_year_with_compensated};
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
use std::collections::{BTreeSet, HashMap, HashSet};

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

fn year_utc_bounds(year: i32) -> (String, String) {
    // +/-3 day buffer covers max stored RFC3339 offset (+/-14h) combined with viewer offset (-12h..+14h).
    (format!("{:04}-12-29", year - 1), format!("{:04}-01-04", year + 1))
}

pub async fn wrapped_cache_version<C: ConnectionTrait>(db: &C) -> Result<i64, DbErr> {
    let query = Query::select()
        .column(Alias::new("version"))
        .from(Alias::new("wrapped_cache_meta"))
        .and_where(Expr::col(Alias::new("id")).eq(1))
        .to_owned();
    let row = db.query_one(&query).await?;
    Ok(row.and_then(|record| record.try_get_by_index::<i64>(0).ok()).unwrap_or(0))
}

async fn frozen_years<C: ConnectionTrait>(db: &C) -> Result<Vec<i32>, DbErr> {
    use annual_wrapped_snapshots::{Column, Entity};
    Entity::find().select_only().column(Column::Year).order_by_desc(Column::Year).into_tuple().all(db).await
}

async fn has_legacy_compensations<C: ConnectionTrait>(db: &C) -> Result<bool, DbErr> {
    use consumption_events::{Column as C, Entity};
    let found: Option<i64> = Entity::find()
        .select_only()
        .column(C::Id)
        .filter(C::EventType.is_in([
            EventType::ItemUnwatched,
            EventType::WatchlistSkipUndone,
            EventType::WatchlistUncompleted,
        ]))
        .filter(C::CompensatesEventId.is_null())
        .into_tuple()
        .one(db)
        .await?;
    Ok(found.is_some())
}

async fn load_explicit_compensated_ids<C: ConnectionTrait>(db: &C) -> Result<HashSet<i64>, DbErr> {
    use consumption_events::{Column as C, Entity};
    let ids: Vec<i64> = Entity::find()
        .select_only()
        .column(C::CompensatesEventId)
        .filter(C::CompensatesEventId.is_not_null())
        .into_tuple()
        .all(db)
        .await?;
    Ok(ids.into_iter().collect())
}

type EventMetaRow = (i64, EventType, Option<String>, Option<i64>, i64, Option<i64>, Option<String>);
type OpenEventStack = Vec<(usize, i64)>;

fn pop_latest_open_meta(stack: Option<&mut OpenEventStack>, compensated: &HashSet<i64>) -> Option<(usize, i64)> {
    let entries = stack?;
    while let Some(&(_, id)) = entries.last() {
        if !compensated.contains(&id) {
            return Some(entries[entries.len() - 1]);
        }
        entries.pop();
    }
    None
}

async fn load_legacy_compensated_and_years<C: ConnectionTrait>(
    db: &C,
    frozen: &[i32],
    current_year: i32,
    offset: FixedOffset,
) -> Result<(HashSet<i64>, Vec<i32>), DbErr> {
    use consumption_events::{Column as C, Entity};
    let rows: Vec<EventMetaRow> = Entity::find()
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
    let mut compensated = HashSet::new();
    let mut item_by_slot: HashMap<(i64, Option<i64>), OpenEventStack> = HashMap::new();
    let mut item_by_key: HashMap<&str, OpenEventStack> = HashMap::new();
    let mut watchlist_open: HashMap<(EventType, i64), OpenEventStack> = HashMap::new();

    for (index, (id, event_type, _, compensates_event_id, watchlist_id, item_id, canonical_work_key)) in
        rows.iter().enumerate()
    {
        match event_type {
            EventType::ItemWatched => {
                item_by_slot.entry((*watchlist_id, *item_id)).or_default().push((index, *id));
                if let Some(work_key) = canonical_work_key.as_deref() {
                    item_by_key.entry(work_key).or_default().push((index, *id));
                }
            }
            EventType::WatchlistSkipped | EventType::WatchlistCompleted => {
                watchlist_open.entry((*event_type, *watchlist_id)).or_default().push((index, *id));
            }
            EventType::ItemUnwatched => {
                let target = compensates_event_id.or_else(|| {
                    let by_slot = pop_latest_open_meta(item_by_slot.get_mut(&(*watchlist_id, *item_id)), &compensated);
                    let by_key = canonical_work_key
                        .as_deref()
                        .and_then(|work_key| pop_latest_open_meta(item_by_key.get_mut(work_key), &compensated));
                    match (by_slot, by_key) {
                        (Some(left), Some(right)) => Some(if left.0 >= right.0 { left.1 } else { right.1 }),
                        (Some(found), None) | (None, Some(found)) => Some(found.1),
                        (None, None) => None,
                    }
                });
                if let Some(target_id) = target {
                    compensated.insert(target_id);
                }
            }
            EventType::WatchlistSkipUndone | EventType::WatchlistUncompleted => {
                let original = if *event_type == EventType::WatchlistSkipUndone {
                    EventType::WatchlistSkipped
                } else {
                    EventType::WatchlistCompleted
                };
                let target = compensates_event_id.or_else(|| {
                    pop_latest_open_meta(watchlist_open.get_mut(&(original, *watchlist_id)), &compensated)
                        .map(|(_, target_id)| target_id)
                });
                if let Some(target_id) = target {
                    compensated.insert(target_id);
                }
            }
            _ => {}
        }
    }

    let mut years: BTreeSet<i32> = std::iter::once(current_year).chain(frozen.iter().copied()).collect();
    for (id, _, occurred_at, ..) in &rows {
        if !compensated.contains(id)
            && let Some(ts) = occurred_at.as_deref().and_then(parse_utc_timestamp)
        {
            years.insert(local_date(ts, offset).year());
        }
    }
    Ok((compensated, years.into_iter().rev().collect()))
}

async fn load_fast_available_years<C: ConnectionTrait>(
    db: &C,
    frozen: &[i32],
    current_year: i32,
    offset: FixedOffset,
) -> Result<Vec<i32>, DbErr> {
    use consumption_events::{Column as C, Entity};
    let compensated_subquery = Query::select()
        .column(C::CompensatesEventId)
        .from(Entity)
        .and_where(Expr::col(C::CompensatesEventId).is_not_null())
        .to_owned();
    let interior_query = Query::select()
        .distinct()
        .expr(Expr::cust("substr(occurred_at, 1, 4)"))
        .from(Entity)
        .and_where(Expr::col(C::OccurredAt).is_not_null())
        .and_where(Expr::cust(
            "substr(occurred_at, 6, 5) NOT IN ('01-01', '01-02', '01-03', '12-29', '12-30', '12-31')",
        ))
        .and_where(Expr::col(C::Id).not_in_subquery(compensated_subquery.clone()))
        .to_owned();
    let boundary_query = Query::select()
        .distinct()
        .column(C::OccurredAt)
        .from(Entity)
        .and_where(Expr::col(C::OccurredAt).is_not_null())
        .and_where(Expr::cust("substr(occurred_at, 6, 5) IN ('01-01', '01-02', '01-03', '12-29', '12-30', '12-31')"))
        .and_where(Expr::col(C::Id).not_in_subquery(compensated_subquery))
        .to_owned();

    let (interior_rows, boundary_rows) =
        tokio::try_join!(db.query_all(&interior_query), db.query_all(&boundary_query))?;
    let mut years: BTreeSet<i32> = std::iter::once(current_year).chain(frozen.iter().copied()).collect();
    for row in interior_rows {
        if let Ok(raw_year) = row.try_get_by_index::<String>(0)
            && let Ok(parsed) = raw_year.parse::<i32>()
        {
            years.insert(parsed);
        }
    }
    for row in boundary_rows {
        if let Ok(raw_ts) = row.try_get_by_index::<String>(0)
            && let Some(ts) = parse_utc_timestamp(&raw_ts)
        {
            years.insert(local_date(ts, offset).year());
        }
    }
    Ok(years.into_iter().rev().collect())
}

async fn load_year_events<C: ConnectionTrait>(db: &C, year: i32) -> Result<Vec<consumption_events::Model>, DbErr> {
    use consumption_events::{Column as C, Entity};
    let (start, end) = year_utc_bounds(year);
    Entity::find().filter(C::OccurredAt.gte(start)).filter(C::OccurredAt.lt(end)).order_by_asc(C::Id).all(db).await
}

async fn load_year_intake<C: ConnectionTrait>(db: &C, year: i32) -> Result<Vec<(String, String)>, DbErr> {
    use watchlist_items::{Column as C, Entity};
    let (start, end) = year_utc_bounds(year);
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
        .map(|(source, media_type, tmdb_id, title, parent_title, added_at)| {
            (canonical_work_key(&source, media_type, &tmdb_id, &title, parent_title.as_deref()), added_at)
        })
        .collect())
}

async fn load_completed_parents<C: ConnectionTrait>(db: &C) -> Result<HashSet<(String, MediaType)>, DbErr> {
    let parent_key_expr = Expr::cust("lower(COALESCE(NULLIF(trim(parent_id), ''), trim(parent_title)))");
    let query = Query::select()
        .expr_as(parent_key_expr.clone(), Alias::new("parent_key"))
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
        .add_group_by([parent_key_expr])
        .and_having(Expr::cust("COUNT(*) > 0 AND SUM(CASE WHEN is_watched != 0 THEN 1 ELSE 0 END) = COUNT(*)"))
        .to_owned();
    let rows = db.query_all(&query).await?;
    let mut completed = HashSet::with_capacity(rows.len());
    for row in rows {
        let key: String = row.try_get_by_index(0)?;
        let media_raw: String = row.try_get_by_index(1)?;
        if let Some(media) = MediaType::parse(&media_raw) {
            completed.insert((key, media));
        }
    }
    Ok(completed)
}

async fn max_event_id<C: ConnectionTrait>(db: &C) -> Result<i64, DbErr> {
    use consumption_events::{Column as C, Entity};
    let latest: Option<i64> =
        Entity::find().select_only().column(C::Id).order_by_desc(C::Id).into_tuple().one(db).await?;
    Ok(latest.unwrap_or(0))
}

async fn project_from_db<C: ConnectionTrait>(
    db: &C,
    compensated: &HashSet<i64>,
    year: i32,
    offset: FixedOffset,
    origin: WrappedOrigin,
) -> Result<WrappedReport, DbErr> {
    let (events, intake, completed_parents) =
        tokio::try_join!(load_year_events(db, year), load_year_intake(db, year), load_completed_parents(db))?;
    Ok(project_year_with_compensated(&events, compensated, &intake, &completed_parents, year, offset, origin))
}

pub async fn load_wrapped_year(
    db: &DatabaseConnection,
    year: i32,
    offset: FixedOffset,
) -> Result<LoadedWrapped, DbErr> {
    let current = current_local_year(offset);
    let (frozen, legacy) = tokio::try_join!(frozen_years(db), has_legacy_compensations(db))?;
    let (compensated, years) = if legacy {
        let (comp, years) = load_legacy_compensated_and_years(db, &frozen, current, offset).await?;
        (Some(comp), years)
    } else {
        (None, load_fast_available_years(db, &frozen, current, offset).await?)
    };

    if year < current
        && let Some(snap) = annual_wrapped_snapshots::Entity::find_by_id(year).one(db).await?
        && snap.timezone_offset_seconds == offset.local_minus_utc()
        && let Ok(mut report) = serde_json::from_str::<WrappedReport>(&snap.payload_json)
    {
        report.origin = WrappedOrigin::Frozen { frozen_at: snap.frozen_at };
        return Ok(LoadedWrapped { report, available_years: years, can_freeze: false });
    }

    let compensated = match compensated {
        Some(existing) => existing,
        None => load_explicit_compensated_ids(db).await?,
    };
    let report = project_from_db(db, &compensated, year, offset, WrappedOrigin::Live).await?;
    Ok(LoadedWrapped { report, available_years: years, can_freeze: year < current })
}

pub async fn freeze_wrapped_year(
    db: &DatabaseConnection,
    year: i32,
    offset: FixedOffset,
) -> Result<WrappedReport, DbErr> {
    use annual_wrapped_snapshots::{ActiveModel, Column as C, Entity};
    let transaction = db.begin_with_options(immediate()).await?;
    let (compensated, last_id, frozen_at) = if has_legacy_compensations(&transaction).await? {
        let (comp, _) = load_legacy_compensated_and_years(&transaction, &[], year, offset).await?;
        (comp, max_event_id(&transaction).await?, now_rfc3339())
    } else {
        (load_explicit_compensated_ids(&transaction).await?, max_event_id(&transaction).await?, now_rfc3339())
    };
    let report = project_from_db(
        &transaction,
        &compensated,
        year,
        offset,
        WrappedOrigin::Frozen { frozen_at: frozen_at.clone() },
    )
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
    let current = current_local_year(offset);
    let frozen = frozen_years(db).await?;
    if has_legacy_compensations(db).await? {
        Ok(load_legacy_compensated_and_years(db, &frozen, current, offset).await?.1)
    } else {
        load_fast_available_years(db, &frozen, current, offset).await
    }
}

pub async fn load_all_events<C: ConnectionTrait>(db: &C) -> Result<Vec<consumption_events::Model>, DbErr> {
    consumption_events::Entity::find().order_by_asc(consumption_events::Column::Id).all(db).await
}
