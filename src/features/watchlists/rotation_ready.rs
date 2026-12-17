use super::storage;
use super::summary::WatchlistSummary;
use super::{CooldownCutoff, ItemOrderMode, MediaType, WatchlistRecord};
use crate::database::entities::{watchlist_items, watchlists};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, Order, QueryFilter, QuerySelect,
    sea_query::{Expr, ExprTrait, Query, SimpleExpr, SubQueryStatement},
};
use std::collections::{HashMap, HashSet};

pub(crate) struct ReadyWatchlist {
    pub id: i64,
    pub next_media_type: MediaType,
}

pub(crate) struct ReadyWatchlists {
    headers: Vec<WatchlistRecord>,
    pub ready_by_recency: Vec<ReadyWatchlist>,
}

impl ReadyWatchlists {
    pub(crate) async fn summaries_for<C: ConnectionTrait>(
        self,
        database: &C,
        ids: &[i64],
    ) -> Result<Vec<WatchlistSummary>, DbErr> {
        super::snapshot::hydrate(database, self.headers, ids).await
    }
}

pub(crate) async fn ready_watchlists<C: ConnectionTrait>(
    database: &C,
    only: Option<&HashSet<i64>>,
) -> Result<ReadyWatchlists, DbErr> {
    let cutoff = CooldownCutoff::read(database).await?;
    let mut headers = storage::all_watchlists(database).await?;
    headers.sort_by(WatchlistRecord::compare_recency);
    let candidate_ids = headers
        .iter()
        .filter(|header| only.is_none_or(|ids| ids.contains(&header.id)))
        .filter(|header| header.is_rotation_candidate(&cutoff))
        .map(|header| header.id)
        .collect::<Vec<_>>();
    let mut media_types = next_unwatched_media_types(database, &candidate_ids).await?;
    let ready_by_recency = candidate_ids
        .into_iter()
        .filter_map(|id| {
            Some(ReadyWatchlist {
                id,
                next_media_type: media_types.remove(&id)?,
            })
        })
        .collect();
    Ok(ReadyWatchlists {
        headers,
        ready_by_recency,
    })
}

pub(crate) async fn ready_ids_among<C: ConnectionTrait>(
    database: &C,
    only: &HashSet<i64>,
) -> Result<HashSet<i64>, DbErr> {
    if only.is_empty() {
        return Ok(HashSet::new());
    }
    let ready = ready_watchlists(database, Some(only)).await?;
    Ok(ready
        .ready_by_recency
        .into_iter()
        .map(|watchlist| watchlist.id)
        .collect())
}

async fn next_unwatched_media_types<C: ConnectionTrait>(
    database: &C,
    watchlist_ids: &[i64],
) -> Result<HashMap<i64, MediaType>, DbErr> {
    let mut media_types = HashMap::new();
    if watchlist_ids.is_empty() {
        return Ok(media_types);
    }
    for mode in [ItemOrderMode::Release, ItemOrderMode::Custom] {
        let mut next_unwatched = Query::select();
        next_unwatched
            .column(watchlist_items::Column::MediaType)
            .from(watchlist_items::Entity)
            .and_where(
                Expr::col((
                    watchlist_items::Entity,
                    watchlist_items::Column::WatchlistId,
                ))
                .equals((watchlists::Entity, watchlists::Column::Id)),
            )
            .and_where(Expr::col(watchlist_items::Column::IsWatched).eq(false))
            .limit(1);
        for expr in mode.order_exprs() {
            next_unwatched.order_by_expr(expr, Order::Asc);
        }
        let rows: Vec<(i64, Option<MediaType>)> = watchlists::Entity::find()
            .select_only()
            .column(watchlists::Column::Id)
            .expr(SimpleExpr::SubQuery(
                None,
                Box::new(SubQueryStatement::SelectStatement(next_unwatched)),
            ))
            .filter(watchlists::Column::ItemOrderMode.eq(mode))
            .filter(watchlists::Column::Id.is_in(watchlist_ids.iter().copied()))
            .into_tuple()
            .all(database)
            .await?;
        media_types.extend(
            rows.into_iter()
                .filter_map(|(id, media_type)| Some((id, media_type?))),
        );
    }
    Ok(media_types)
}
