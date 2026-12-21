//! SQLite reads and materialized annual snapshot storage for year-in-review.

use super::events::{canonical_work_key, now_rfc3339};
use super::model::{WrappedOrigin, WrappedReport, media_has_parents};
use super::project::{available_years, parent_key, project_year};
use crate::database::entities::{annual_wrapped_snapshots, consumption_events, media_type::MediaType, watchlist_items};
use crate::features::watchlists::storage::immediate;
use chrono::{Datelike, FixedOffset, Local, NaiveDate};
use sea_orm::{
    ConnectionTrait, DatabaseConnection, DbErr, EntityTrait, QueryOrder, QuerySelect, Set, TransactionTrait,
    sea_query::OnConflict,
};
use std::collections::{HashMap, HashSet};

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

async fn frozen_years<C: ConnectionTrait>(db: &C) -> Result<Vec<i32>, DbErr> {
    use annual_wrapped_snapshots::{Column, Entity};
    Entity::find().select_only().column(Column::Year).order_by_desc(Column::Year).into_tuple().all(db).await
}

async fn project_from_db<C: ConnectionTrait>(
    db: &C,
    events: &[consumption_events::Model],
    year: i32,
    offset: FixedOffset,
    origin: WrappedOrigin,
) -> Result<WrappedReport, DbErr> {
    let items = watchlist_items::Entity::find().all(db).await?;
    let mut intake = Vec::with_capacity(items.len());
    let mut parents: HashMap<(i64, String, MediaType), (usize, usize)> = HashMap::new();
    for item in items {
        intake.push((
            canonical_work_key(&item.source, item.media_type, &item.tmdb_id, &item.title, item.parent_title.as_deref()),
            item.added_at,
        ));
        let has_title = item.parent_title.as_deref().is_some_and(|t| !t.trim().is_empty());
        if media_has_parents(item.media_type)
            && has_title
            && let Some(key) = parent_key(item.parent_id.as_deref(), item.parent_title.as_deref())
        {
            let counts = parents.entry((item.watchlist_id, key, item.media_type)).or_default();
            counts.0 += 1;
            counts.1 += usize::from(item.is_watched);
        }
    }
    let completed_parents: HashSet<_> =
        parents.into_iter().filter(|(_, (t, w))| *t > 0 && t == w).map(|((_, k, m), _)| (k, m)).collect();
    Ok(project_year(events, &intake, &completed_parents, year, offset, origin))
}

pub async fn load_wrapped_year(
    db: &DatabaseConnection,
    year: i32,
    offset: FixedOffset,
) -> Result<LoadedWrapped, DbErr> {
    let (current, frozen, events) = (current_local_year(offset), frozen_years(db).await?, load_all_events(db).await?);
    let years = available_years(&events, &frozen, current, offset);
    if year < current
        && let Some(snap) = annual_wrapped_snapshots::Entity::find_by_id(year).one(db).await?
        && snap.timezone_offset_seconds == offset.local_minus_utc()
        && let Ok(mut report) = serde_json::from_str::<WrappedReport>(&snap.payload_json)
    {
        report.origin = WrappedOrigin::Frozen { frozen_at: snap.frozen_at };
        return Ok(LoadedWrapped { report, available_years: years, can_freeze: false });
    }
    let report = project_from_db(db, &events, year, offset, WrappedOrigin::Live).await?;
    Ok(LoadedWrapped { report, available_years: years, can_freeze: year < current })
}

pub async fn freeze_wrapped_year(
    db: &DatabaseConnection,
    year: i32,
    offset: FixedOffset,
) -> Result<WrappedReport, DbErr> {
    use annual_wrapped_snapshots::{ActiveModel, Column as C, Entity};
    let tx = db.begin_with_options(immediate()).await?;
    let (events, frozen_at) = (load_all_events(&tx).await?, now_rfc3339());
    let report =
        project_from_db(&tx, &events, year, offset, WrappedOrigin::Frozen { frozen_at: frozen_at.clone() }).await?;
    let json = serde_json::to_string(&report).map_err(|e| DbErr::Custom(format!("Serialize snapshot: {e}")))?;
    let model = ActiveModel {
        year: Set(year),
        timezone_offset_seconds: Set(offset.local_minus_utc()),
        last_event_id: Set(events.last().map_or(0, |e| e.id)),
        frozen_at: Set(frozen_at),
        payload_json: Set(json),
    };
    let cols = [C::TimezoneOffsetSeconds, C::LastEventId, C::FrozenAt, C::PayloadJson];
    Entity::insert(model).on_conflict(OnConflict::column(C::Year).update_columns(cols).to_owned()).exec(&tx).await?;
    tx.commit().await?;
    Ok(report)
}

pub async fn load_available_years(db: &DatabaseConnection, offset: FixedOffset) -> Result<Vec<i32>, DbErr> {
    Ok(available_years(&load_all_events(db).await?, &frozen_years(db).await?, current_local_year(offset), offset))
}

pub async fn load_all_events<C: ConnectionTrait>(db: &C) -> Result<Vec<consumption_events::Model>, DbErr> {
    consumption_events::Entity::find().order_by_asc(consumption_events::Column::Id).all(db).await
}
