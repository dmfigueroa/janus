//! Rotation ranking reads: every watchlist header with the media type of its
//! next unwatched item, without counting or loading items.

use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, FromQueryResult, QuerySelect, QueryTrait,
    sea_query::{Alias, Expr, Query, SelectStatement, SimpleExpr},
};

use super::{CooldownCutoff, ItemOrderMode, MediaType, WatchlistRecord, WatchlistSummary};
use crate::database::entities::watchlists;

pub(crate) const NEXT_MEDIA_TYPE: &str = "next_media_type";

#[derive(Clone, Debug)]
pub(crate) struct WatchlistRank {
    pub watchlist: WatchlistRecord,
    pub next_media_type: Option<MediaType>,
}

impl From<&WatchlistSummary> for WatchlistRank {
    fn from(summary: &WatchlistSummary) -> Self {
        Self {
            watchlist: summary.watchlist.clone(),
            next_media_type: summary
                .stats
                .next_unwatched
                .as_ref()
                .map(|item| item.media_type),
        }
    }
}

pub(crate) async fn ranks_in<C: ConnectionTrait>(
    database: &C,
) -> Result<Vec<WatchlistRank>, DbErr> {
    let select = watchlists::Entity::find()
        .expr_as(next_unwatched_media_type(), NEXT_MEDIA_TYPE)
        .into_query();
    database
        .query_all(&select)
        .await?
        .iter()
        .map(|row| {
            Ok(WatchlistRank {
                watchlist: WatchlistRecord::from_query_result(row, "")?,
                next_media_type: row.try_get("", NEXT_MEDIA_TYPE)?,
            })
        })
        .collect()
}

/// Unpaused watchlists outside their cool-down: `id`, `last_watched_at`,
/// `created_at` and [`NEXT_MEDIA_TYPE`], which is NULL once every item is watched.
pub(crate) fn rotating_watchlists(cutoff: &CooldownCutoff) -> SelectStatement {
    Query::select()
        .columns([
            watchlists::Column::Id,
            watchlists::Column::LastWatchedAt,
            watchlists::Column::CreatedAt,
        ])
        .expr_as(next_unwatched_media_type(), Alias::new(NEXT_MEDIA_TYPE))
        .from(watchlists::Entity)
        .and_where(watchlists::Column::PausedAt.is_null())
        .cond_where(cutoff.admits())
        .to_owned()
}

/// Media type of the next unwatched item of the enclosing `watchlists` row,
/// which must expose `id` and `item_order_mode`.
pub(crate) fn next_unwatched_media_type() -> SimpleExpr {
    Expr::case(
        watchlists::Column::ItemOrderMode.eq(ItemOrderMode::Release),
        ItemOrderMode::Release.next_unwatched_media_type(),
    )
    .finally(ItemOrderMode::Custom.next_unwatched_media_type())
    .into()
}
