//! Append-only consumption event log writer with event-carried state transfer.

use crate::database::entities::{
    consumption_event_type::ConsumptionEventType as EventType, consumption_events, media_type::MediaType,
    watchlist_items::Model as Item,
};
use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QueryOrder, QuerySelect, Set,
    sea_query::{Expr, ExprTrait, Func, Query},
};
use std::time::SystemTime;

/// `Unknown` records a back-catalog checkoff (`occurred_at = NULL`) so it never pollutes the current year.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum EventTimestamp {
    #[default]
    Now,
    At(String),
    Unknown,
}

pub(crate) fn now_rfc3339() -> String {
    DateTime::<Utc>::from(SystemTime::now()).format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

pub fn canonical_work_key(src: &str, media: MediaType, ext: &str, title: &str, parent: Option<&str>) -> String {
    let (src, ext, kind) = (src.trim().to_ascii_lowercase(), ext.trim(), media.as_str());
    if !ext.is_empty() {
        format!("{src}:{kind}:{ext}")
    } else {
        let (p, t) = (parent.unwrap_or("").trim().to_ascii_lowercase(), title.trim().to_ascii_lowercase());
        format!("{src}:{kind}:{p}:{t}")
    }
}

async fn append<C: ConnectionTrait>(
    tx: &C,
    kind: EventType,
    ts: (String, Option<String>),
    comp: Option<i64>,
    wl: (i64, &str),
    i: Option<&Item>,
    total: Option<i64>,
) -> Result<(), DbErr> {
    let key = i.map(|x| canonical_work_key(&x.source, x.media_type, &x.tmdb_id, &x.title, x.parent_title.as_deref()));
    consumption_events::ActiveModel {
        event_type: Set(kind),
        recorded_at: Set(ts.0),
        occurred_at: Set(ts.1),
        compensates_event_id: Set(comp),
        watchlist_id: Set(wl.0),
        watchlist_name: Set(wl.1.to_owned()),
        item_id: Set(i.map(|x| x.id)),
        canonical_work_key: Set(key),
        source: Set(i.map(|x| x.source.clone())),
        external_id: Set(i.map(|x| x.tmdb_id.clone())),
        media_type: Set(i.map(|x| x.media_type)),
        title: Set(i.map(|x| x.title.clone())),
        parent_id: Set(i.and_then(|x| x.parent_id.clone())),
        parent_title: Set(i.and_then(|x| x.parent_title.clone())),
        season: Set(i.and_then(|x| x.season)),
        episode: Set(i.and_then(|x| x.episode.clone())),
        poster_path: Set(i.and_then(|x| x.poster_path.clone())),
        release_date: Set(i.and_then(|x| x.release_date.clone())),
        vote_average: Set(i.and_then(|x| x.vote_average)),
        runtime: Set(i.and_then(|x| x.runtime)),
        authors: Set(i.and_then(|x| x.authors.clone())),
        item_added_at: Set(i.map(|x| x.added_at.clone())),
        watchlist_total_items: Set(total),
        ..Default::default()
    }
    .insert(tx)
    .await?;
    Ok(())
}

pub(crate) async fn record_watch_and_completion<C: ConnectionTrait>(
    tx: &C,
    wl_name: &str,
    item: &Item,
    ts: EventTimestamp,
) -> Result<(), DbErr> {
    let rec = now_rfc3339();
    let occ = match ts {
        EventTimestamp::Now => Some(rec.clone()),
        EventTimestamp::At(s) => Some(s),
        EventTimestamp::Unknown => None,
    };
    let wl = (item.watchlist_id, wl_name);
    append(tx, EventType::ItemWatched, (rec.clone(), occ.clone()), None, wl, Some(item), None).await?;
    if let Some(total) = completed_item_count(tx, item.watchlist_id).await? {
        append(tx, EventType::WatchlistCompleted, (rec, occ), None, wl, None, Some(total)).await?;
    }
    Ok(())
}

pub(crate) async fn record_unwatch_and_uncomplete<C: ConnectionTrait>(
    tx: &C,
    wl_name: &str,
    item: &Item,
    prev_total: Option<i64>,
) -> Result<(), DbErr> {
    let rec = now_rfc3339();
    let key =
        canonical_work_key(&item.source, item.media_type, &item.tmdb_id, &item.title, item.parent_title.as_deref());
    let prior = match latest_open(tx, EventType::ItemWatched, Some((item.watchlist_id, Some(item.id))), None).await? {
        Some(found) => Some(found),
        None => latest_open(tx, EventType::ItemWatched, None, Some(&key)).await?,
    };
    let (comp, occ) = prior.map_or_else(|| (None, Some(rec.clone())), |(id, ts)| (Some(id), ts));
    append(tx, EventType::ItemUnwatched, (rec, occ), comp, (item.watchlist_id, wl_name), Some(item), None).await?;
    if prev_total.is_some() {
        record_watchlist(
            tx,
            EventType::WatchlistUncompleted,
            Some(EventType::WatchlistCompleted),
            (item.watchlist_id, wl_name),
            None,
            prev_total,
        )
        .await?;
    }
    Ok(())
}

pub(crate) async fn record_watchlist<C: ConnectionTrait>(
    tx: &C,
    kind: EventType,
    compensates_kind: Option<EventType>,
    wl: (i64, &str),
    item: Option<&Item>,
    total: Option<i64>,
) -> Result<(), DbErr> {
    let rec = now_rfc3339();
    if let Some(orig) = compensates_kind {
        if let Some((id, occ)) = latest_open(tx, orig, Some((wl.0, None)), None).await? {
            append(tx, kind, (rec, occ), Some(id), wl, item, total).await?;
        }
        Ok(())
    } else {
        append(tx, kind, (rec.clone(), Some(rec)), None, wl, item, total).await
    }
}

pub(crate) async fn completed_item_count<C: ConnectionTrait>(tx: &C, watchlist_id: i64) -> Result<Option<i64>, DbErr> {
    use crate::database::entities::watchlist_items::{Column, Entity};
    let watched = Expr::case(Expr::col(Column::IsWatched), 1).finally(0);
    let row: Option<(i64, i64)> = Entity::find()
        .select_only()
        .column_as(Column::Id.count(), "total")
        .expr_as(Func::coalesce([Expr::from(Func::sum(watched)), Expr::val(0)]), "watched")
        .filter(Column::WatchlistId.eq(watchlist_id))
        .into_tuple()
        .one(tx)
        .await?;
    Ok(row.and_then(|(total, done)| (total > 0 && done == total).then_some(total)))
}

async fn latest_open<C: ConnectionTrait>(
    tx: &C,
    kind: EventType,
    wl: Option<(i64, Option<i64>)>,
    key: Option<&str>,
) -> Result<Option<(i64, Option<String>)>, DbErr> {
    use consumption_events::{Column as C, Entity as E};
    let used = Query::select()
        .column(C::CompensatesEventId)
        .from(E)
        .and_where(Expr::col(C::CompensatesEventId).is_not_null())
        .to_owned();
    let mut q = E::find()
        .select_only()
        .columns([C::Id, C::OccurredAt])
        .filter(C::EventType.eq(kind))
        .filter(Expr::col(C::Id).not_in_subquery(used))
        .order_by_desc(C::Id);
    if let Some((wid, iid)) = wl {
        q = q.filter(C::WatchlistId.eq(wid));
        if let Some(id) = iid {
            q = q.filter(C::ItemId.eq(id));
        }
    }
    if let Some(k) = key {
        q = q.filter(C::CanonicalWorkKey.eq(k));
    }
    q.into_tuple().one(tx).await
}
