//! Append-only consumption event log writer with event-carried state transfer.

use crate::database::entities::{
    consumption_event_type::ConsumptionEventType, consumption_events, media_type::MediaType, watchlist_items,
};
use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QueryOrder, QuerySelect, Set,
    sea_query::{Expr, ExprTrait, Func, Query},
};
use std::time::SystemTime;

/// Bitemporal event occurrence time supplied by mutations.
/// `Unknown` records a back-catalog checkoff (`occurred_at = NULL`) so it never pollutes the current year.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum EventTimestamp {
    #[default]
    Now,
    At(String),
    Unknown,
}

impl EventTimestamp {
    pub(crate) fn resolve(self, recorded_at: &str) -> Option<String> {
        match self {
            Self::Now => Some(recorded_at.to_owned()),
            Self::At(timestamp) => Some(timestamp),
            Self::Unknown => None,
        }
    }
}

pub(crate) fn now_rfc3339() -> String {
    DateTime::<Utc>::from(SystemTime::now()).format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

pub fn canonical_work_key(
    source: &str,
    media_type: MediaType,
    external_id: &str,
    title: &str,
    parent_title: Option<&str>,
) -> String {
    let source = source.trim().to_ascii_lowercase();
    let external = external_id.trim();
    if !external.is_empty() {
        format!("{source}:{}:{external}", media_type.as_str())
    } else {
        let parent = parent_title.unwrap_or("").trim().to_ascii_lowercase();
        let title = title.trim().to_ascii_lowercase();
        format!("{source}:{}:{parent}:{title}", media_type.as_str())
    }
}

pub(crate) fn item_work_key(item: &watchlist_items::Model) -> String {
    canonical_work_key(&item.source, item.media_type, &item.tmdb_id, &item.title, item.parent_title.as_deref())
}

pub(crate) async fn record_item_watched<C: ConnectionTrait>(
    transaction: &C,
    watchlist_name: &str,
    item: &watchlist_items::Model,
    occurred_at: EventTimestamp,
) -> Result<(i64, Option<String>), DbErr> {
    let recorded_at = now_rfc3339();
    let resolved_occurred = occurred_at.resolve(&recorded_at);
    let id = insert_item_event(
        transaction,
        ConsumptionEventType::ItemWatched,
        &recorded_at,
        resolved_occurred.clone(),
        None,
        watchlist_name,
        item,
    )
    .await?;
    Ok((id, resolved_occurred))
}

pub(crate) async fn record_item_unwatched<C: ConnectionTrait>(
    transaction: &C,
    watchlist_name: &str,
    item: &watchlist_items::Model,
) -> Result<i64, DbErr> {
    let recorded_at = now_rfc3339();
    let work_key = item_work_key(item);
    let compensated = latest_uncompensated_item_watch(transaction, item.watchlist_id, item.id, &work_key).await?;
    let (compensates_event_id, occurred_at) = match compensated {
        Some((event_id, original_occurred_at)) => (Some(event_id), original_occurred_at),
        None => (None, Some(recorded_at.clone())),
    };
    insert_item_event(
        transaction,
        ConsumptionEventType::ItemUnwatched,
        &recorded_at,
        occurred_at,
        compensates_event_id,
        watchlist_name,
        item,
    )
    .await
}

pub(crate) async fn record_watchlist_completed<C: ConnectionTrait>(
    transaction: &C,
    watchlist_id: i64,
    watchlist_name: &str,
    total_items: i64,
    occurred_at: Option<String>,
) -> Result<i64, DbErr> {
    let recorded_at = now_rfc3339();
    insert_watchlist_event(
        transaction,
        ConsumptionEventType::WatchlistCompleted,
        &recorded_at,
        occurred_at,
        None,
        watchlist_id,
        watchlist_name,
        None,
        Some(total_items),
    )
    .await
}

pub(crate) async fn record_watchlist_uncompleted<C: ConnectionTrait>(
    transaction: &C,
    watchlist_id: i64,
    watchlist_name: &str,
    total_items: i64,
) -> Result<Option<i64>, DbErr> {
    let Some((event_id, original_occurred_at)) =
        latest_uncompensated_watchlist_event(transaction, ConsumptionEventType::WatchlistCompleted, watchlist_id)
            .await?
    else {
        return Ok(None);
    };
    let recorded_at = now_rfc3339();
    let id = insert_watchlist_event(
        transaction,
        ConsumptionEventType::WatchlistUncompleted,
        &recorded_at,
        original_occurred_at,
        Some(event_id),
        watchlist_id,
        watchlist_name,
        None,
        Some(total_items),
    )
    .await?;
    Ok(Some(id))
}

pub(crate) async fn record_watchlist_skipped<C: ConnectionTrait>(
    transaction: &C,
    watchlist_id: i64,
    watchlist_name: &str,
    skipped_item: Option<&watchlist_items::Model>,
) -> Result<i64, DbErr> {
    let recorded_at = now_rfc3339();
    insert_watchlist_event(
        transaction,
        ConsumptionEventType::WatchlistSkipped,
        &recorded_at,
        Some(recorded_at.clone()),
        None,
        watchlist_id,
        watchlist_name,
        skipped_item,
        None,
    )
    .await
}

pub(crate) async fn record_watchlist_skip_undone<C: ConnectionTrait>(
    transaction: &C,
    watchlist_id: i64,
    watchlist_name: &str,
    skipped_item: Option<&watchlist_items::Model>,
) -> Result<Option<i64>, DbErr> {
    let Some((event_id, original_occurred_at)) =
        latest_uncompensated_watchlist_event(transaction, ConsumptionEventType::WatchlistSkipped, watchlist_id).await?
    else {
        return Ok(None);
    };
    let recorded_at = now_rfc3339();
    let id = insert_watchlist_event(
        transaction,
        ConsumptionEventType::WatchlistSkipUndone,
        &recorded_at,
        original_occurred_at,
        Some(event_id),
        watchlist_id,
        watchlist_name,
        skipped_item,
        None,
    )
    .await?;
    Ok(Some(id))
}

pub(crate) async fn record_watchlist_paused<C: ConnectionTrait>(
    transaction: &C,
    watchlist_id: i64,
    watchlist_name: &str,
) -> Result<i64, DbErr> {
    let recorded_at = now_rfc3339();
    insert_watchlist_event(
        transaction,
        ConsumptionEventType::WatchlistPaused,
        &recorded_at,
        Some(recorded_at.clone()),
        None,
        watchlist_id,
        watchlist_name,
        None,
        None,
    )
    .await
}

pub(crate) async fn record_watchlist_resumed<C: ConnectionTrait>(
    transaction: &C,
    watchlist_id: i64,
    watchlist_name: &str,
) -> Result<i64, DbErr> {
    let recorded_at = now_rfc3339();
    insert_watchlist_event(
        transaction,
        ConsumptionEventType::WatchlistResumed,
        &recorded_at,
        Some(recorded_at.clone()),
        None,
        watchlist_id,
        watchlist_name,
        None,
        None,
    )
    .await
}

/// Returns `Some(total_items)` if the watchlist has at least one item and every item is watched.
pub(crate) async fn completed_item_count<C: ConnectionTrait>(
    transaction: &C,
    watchlist_id: i64,
) -> Result<Option<i64>, DbErr> {
    use watchlist_items::Column;
    let watched_case = Expr::case(Expr::col(Column::IsWatched), 1).finally(0);
    let row: Option<(i64, i64)> = watchlist_items::Entity::find()
        .select_only()
        .column_as(Column::Id.count(), "total")
        .expr_as(Func::coalesce([Expr::from(Func::sum(watched_case)), Expr::val(0)]), "watched")
        .filter(Column::WatchlistId.eq(watchlist_id))
        .into_tuple()
        .one(transaction)
        .await?;
    Ok(row.and_then(|(total, watched)| (total > 0 && watched == total).then_some(total)))
}

async fn insert_item_event<C: ConnectionTrait>(
    transaction: &C,
    event_type: ConsumptionEventType,
    recorded_at: &str,
    occurred_at: Option<String>,
    compensates_event_id: Option<i64>,
    watchlist_name: &str,
    item: &watchlist_items::Model,
) -> Result<i64, DbErr> {
    let active = consumption_events::ActiveModel {
        event_type: Set(event_type),
        recorded_at: Set(recorded_at.to_owned()),
        occurred_at: Set(occurred_at),
        compensates_event_id: Set(compensates_event_id),
        watchlist_id: Set(item.watchlist_id),
        watchlist_name: Set(watchlist_name.to_owned()),
        item_id: Set(Some(item.id)),
        canonical_work_key: Set(Some(item_work_key(item))),
        source: Set(Some(item.source.clone())),
        external_id: Set(Some(item.tmdb_id.clone())),
        media_type: Set(Some(item.media_type)),
        title: Set(Some(item.title.clone())),
        parent_id: Set(item.parent_id.clone()),
        parent_title: Set(item.parent_title.clone()),
        season: Set(item.season),
        episode: Set(item.episode.clone()),
        poster_path: Set(item.poster_path.clone()),
        release_date: Set(item.release_date.clone()),
        vote_average: Set(item.vote_average),
        runtime: Set(item.runtime),
        authors: Set(item.authors.clone()),
        item_added_at: Set(Some(item.added_at.clone())),
        watchlist_total_items: Set(None),
        ..Default::default()
    };
    Ok(active.insert(transaction).await?.id)
}

#[allow(clippy::too_many_arguments)]
async fn insert_watchlist_event<C: ConnectionTrait>(
    transaction: &C,
    event_type: ConsumptionEventType,
    recorded_at: &str,
    occurred_at: Option<String>,
    compensates_event_id: Option<i64>,
    watchlist_id: i64,
    watchlist_name: &str,
    item: Option<&watchlist_items::Model>,
    watchlist_total_items: Option<i64>,
) -> Result<i64, DbErr> {
    let active = consumption_events::ActiveModel {
        event_type: Set(event_type),
        recorded_at: Set(recorded_at.to_owned()),
        occurred_at: Set(occurred_at),
        compensates_event_id: Set(compensates_event_id),
        watchlist_id: Set(watchlist_id),
        watchlist_name: Set(watchlist_name.to_owned()),
        item_id: Set(item.map(|row| row.id)),
        canonical_work_key: Set(item.map(item_work_key)),
        source: Set(item.map(|row| row.source.clone())),
        external_id: Set(item.map(|row| row.tmdb_id.clone())),
        media_type: Set(item.map(|row| row.media_type)),
        title: Set(item.map(|row| row.title.clone())),
        parent_id: Set(item.and_then(|row| row.parent_id.clone())),
        parent_title: Set(item.and_then(|row| row.parent_title.clone())),
        season: Set(item.and_then(|row| row.season)),
        episode: Set(item.and_then(|row| row.episode.clone())),
        poster_path: Set(item.and_then(|row| row.poster_path.clone())),
        release_date: Set(item.and_then(|row| row.release_date.clone())),
        vote_average: Set(item.and_then(|row| row.vote_average)),
        runtime: Set(item.and_then(|row| row.runtime)),
        authors: Set(item.and_then(|row| row.authors.clone())),
        item_added_at: Set(item.map(|row| row.added_at.clone())),
        watchlist_total_items: Set(watchlist_total_items),
        ..Default::default()
    };
    Ok(active.insert(transaction).await?.id)
}

fn compensated_ids_subquery() -> sea_orm::sea_query::SelectStatement {
    use consumption_events::{Column, Entity};
    Query::select()
        .column(Column::CompensatesEventId)
        .from(Entity)
        .and_where(Expr::col(Column::CompensatesEventId).is_not_null())
        .to_owned()
}

async fn latest_uncompensated_item_watch<C: ConnectionTrait>(
    transaction: &C,
    watchlist_id: i64,
    item_id: i64,
    canonical_work_key: &str,
) -> Result<Option<(i64, Option<String>)>, DbErr> {
    use consumption_events::{Column, Entity};
    let by_item = Entity::find()
        .select_only()
        .columns([Column::Id, Column::OccurredAt])
        .filter(Column::EventType.eq(ConsumptionEventType::ItemWatched))
        .filter(Column::WatchlistId.eq(watchlist_id))
        .filter(Column::ItemId.eq(item_id))
        .filter(Expr::col(Column::Id).not_in_subquery(compensated_ids_subquery()))
        .order_by_desc(Column::Id)
        .into_tuple::<(i64, Option<String>)>()
        .one(transaction)
        .await?;
    if by_item.is_some() {
        return Ok(by_item);
    }
    Entity::find()
        .select_only()
        .columns([Column::Id, Column::OccurredAt])
        .filter(Column::EventType.eq(ConsumptionEventType::ItemWatched))
        .filter(Column::CanonicalWorkKey.eq(canonical_work_key))
        .filter(Expr::col(Column::Id).not_in_subquery(compensated_ids_subquery()))
        .order_by_desc(Column::Id)
        .into_tuple::<(i64, Option<String>)>()
        .one(transaction)
        .await
}

async fn latest_uncompensated_watchlist_event<C: ConnectionTrait>(
    transaction: &C,
    event_type: ConsumptionEventType,
    watchlist_id: i64,
) -> Result<Option<(i64, Option<String>)>, DbErr> {
    use consumption_events::{Column, Entity};
    Entity::find()
        .select_only()
        .columns([Column::Id, Column::OccurredAt])
        .filter(Column::EventType.eq(event_type))
        .filter(Column::WatchlistId.eq(watchlist_id))
        .filter(Expr::col(Column::Id).not_in_subquery(compensated_ids_subquery()))
        .order_by_desc(Column::Id)
        .into_tuple::<(i64, Option<String>)>()
        .one(transaction)
        .await
}
