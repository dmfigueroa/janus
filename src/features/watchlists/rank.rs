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

impl WatchlistRank {
    pub(crate) async fn load_all<C: ConnectionTrait>(database: &C) -> Result<Vec<Self>, DbErr> {
        let select = watchlists::Entity::find()
            .expr_as(next_unwatched_media_type(), NEXT_MEDIA_TYPE)
            .into_query();
        database
            .query_all(&select)
            .await?
            .iter()
            .map(|row| {
                Ok(Self {
                    watchlist: WatchlistRecord::from_query_result(row, "")?,
                    next_media_type: row.try_get("", NEXT_MEDIA_TYPE)?,
                })
            })
            .collect()
    }

    pub(crate) async fn load_sorted<C: ConnectionTrait>(database: &C) -> Result<Vec<Self>, DbErr> {
        let mut ranks = Self::load_all(database).await?;
        ranks.sort_by(|left, right| left.watchlist.compare_recency(&right.watchlist));
        Ok(ranks)
    }
}

pub(crate) fn select_rotating_watchlists(cutoff: &CooldownCutoff) -> SelectStatement {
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

pub(crate) fn next_unwatched_media_type() -> SimpleExpr {
    Expr::case(
        watchlists::Column::ItemOrderMode.eq(ItemOrderMode::Release),
        ItemOrderMode::Release.next_unwatched_media_type(),
    )
    .finally(ItemOrderMode::Custom.next_unwatched_media_type())
    .into()
}
