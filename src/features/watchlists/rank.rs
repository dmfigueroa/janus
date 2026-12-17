//! Rotation ranking reads: every watchlist header with the media type of its
//! next unwatched item, without counting or loading items.

use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, FromQueryResult, QuerySelect, QueryTrait,
    sea_query::Expr,
};

use super::{ItemOrderMode, MediaType, WatchlistRecord, WatchlistSummary};
use crate::database::entities::watchlists;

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
    let next_media_type = Expr::case(
        watchlists::Column::ItemOrderMode.eq(ItemOrderMode::Release),
        ItemOrderMode::Release.next_unwatched_media_type(),
    )
    .finally(ItemOrderMode::Custom.next_unwatched_media_type());
    let select = watchlists::Entity::find()
        .expr_as(next_media_type, "next_media_type")
        .into_query();
    database
        .query_all(&select)
        .await?
        .iter()
        .map(|row| {
            Ok(WatchlistRank {
                watchlist: WatchlistRecord::from_query_result(row, "")?,
                next_media_type: row.try_get("", "next_media_type")?,
            })
        })
        .collect()
}
