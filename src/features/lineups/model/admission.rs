use super::SystemLineupKey;
use crate::database::entities::{lineup_watchlists, watchlist_items, watchlists};
use crate::features::lineups::storage::StoredLineup;
use crate::features::watchlists::{CooldownCutoff, MediaType, next_unwatched_media_type};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr,
    sea_query::{
        Alias, CommonTableExpression, Expr, ExprTrait, Order, Query, SelectStatement, WithQuery,
    },
};

#[derive(Default, Debug)]
pub struct Admission {
    media_types: Vec<MediaType>,
    custom_lineup_ids: Vec<i64>,
}

impl<'a> FromIterator<&'a StoredLineup> for Admission {
    fn from_iter<I: IntoIterator<Item = &'a StoredLineup>>(lineups: I) -> Self {
        let mut admission = Self::default();
        for lineup in lineups {
            match lineup {
                StoredLineup::System { system_key, .. } => {
                    admission
                        .media_types
                        .extend(MediaType::ALL.into_iter().filter(|media_type| {
                            SystemLineupKey::for_media_type(*media_type) == *system_key
                        }));
                }
                StoredLineup::Custom { identity } => admission.custom_lineup_ids.push(identity.id),
            }
        }
        admission
    }
}

impl Admission {
    pub async fn load_next_ids<C: ConnectionTrait>(
        &self,
        database: &C,
        cutoff: &CooldownCutoff,
        limit: usize,
    ) -> Result<Vec<i64>, DbErr> {
        if self.media_types.is_empty() {
            if self.custom_lineup_ids.is_empty() {
                return Ok(Vec::new());
            }
            return database
                .query_all(&self.select_custom_next_ids(cutoff, limit))
                .await?
                .iter()
                .map(|row| row.try_get_by_index(0))
                .collect();
        }
        database
            .query_all(&self.select_next_ids(cutoff, limit))
            .await?
            .iter()
            .map(|row| row.try_get_by_index(0))
            .collect()
    }

    pub async fn has_eligible<C: ConnectionTrait>(
        &self,
        database: &C,
        cutoff: &CooldownCutoff,
    ) -> Result<bool, DbErr> {
        if self.media_types.is_empty() {
            if self.custom_lineup_ids.is_empty() {
                return Ok(false);
            }
            return Ok(database
                .query_one(&self.select_custom_next_ids(cutoff, 1))
                .await?
                .is_some());
        }
        let select = Query::select()
            .expr(Expr::val(1))
            .from(watchlists::Entity)
            .and_where(watchlists::Column::PausedAt.is_null())
            .cond_where(cutoff.admits())
            .and_where(self.holds())
            .limit(1)
            .to_owned();
        Ok(database.query_one(&select).await?.is_some())
    }

    fn select_custom_next_ids(&self, cutoff: &CooldownCutoff, limit: usize) -> SelectStatement {
        let members = Query::select()
            .column(lineup_watchlists::Column::WatchlistId)
            .from(lineup_watchlists::Entity)
            .and_where(
                lineup_watchlists::Column::LineupId.is_in(self.custom_lineup_ids.iter().copied()),
            )
            .to_owned();
        let has_unwatched = Query::select()
            .expr(Expr::val(1))
            .from(watchlist_items::Entity)
            .and_where(
                Expr::col((
                    watchlist_items::Entity,
                    watchlist_items::Column::WatchlistId,
                ))
                .equals((watchlists::Entity, watchlists::Column::Id)),
            )
            .and_where(
                Expr::col((watchlist_items::Entity, watchlist_items::Column::IsWatched)).eq(false),
            )
            .to_owned();
        let mut select = Query::select();
        select
            .column((watchlists::Entity, watchlists::Column::Id))
            .from(watchlists::Entity)
            .and_where(Expr::col((watchlists::Entity, watchlists::Column::Id)).in_subquery(members))
            .and_where(watchlists::Column::PausedAt.is_null())
            .cond_where(cutoff.admits())
            .and_where(Expr::exists(has_unwatched))
            .limit(limit as u64);
        for column in [
            watchlists::Column::LastWatchedAt,
            watchlists::Column::CreatedAt,
            watchlists::Column::Id,
        ] {
            select.order_by((watchlists::Entity, column), Order::Asc);
        }
        select
    }

    fn select_next_ids(&self, cutoff: &CooldownCutoff, limit: usize) -> WithQuery {
        let candidates = Alias::new("candidates");
        let mut body = Query::select();
        body.columns([
            watchlists::Column::Id,
            watchlists::Column::ItemOrderMode,
            watchlists::Column::LastWatchedAt,
            watchlists::Column::CreatedAt,
        ])
        .from(watchlists::Entity)
        .and_where(watchlists::Column::PausedAt.is_null())
        .cond_where(cutoff.admits());
        for column in [
            watchlists::Column::LastWatchedAt,
            watchlists::Column::CreatedAt,
            watchlists::Column::Id,
        ] {
            body.order_by(column, Order::Asc);
        }
        let cte = CommonTableExpression::new()
            .table_name(candidates.clone())
            .query(body)
            .materialized(true)
            .to_owned();
        let mut select = Query::select();
        select
            .column((watchlists::Entity, watchlists::Column::Id))
            .from_subquery(
                Query::select()
                    .columns([
                        watchlists::Column::Id,
                        watchlists::Column::ItemOrderMode,
                        watchlists::Column::LastWatchedAt,
                        watchlists::Column::CreatedAt,
                    ])
                    .from(candidates)
                    .to_owned(),
                watchlists::Entity,
            )
            .and_where(self.holds())
            .limit(limit as u64);
        for column in [
            watchlists::Column::LastWatchedAt,
            watchlists::Column::CreatedAt,
            watchlists::Column::Id,
        ] {
            select.order_by((watchlists::Entity, column), Order::Asc);
        }
        select.clone().with(Query::with().cte(cte).to_owned())
    }

    fn holds(&self) -> Expr {
        let members = Query::select()
            .column(lineup_watchlists::Column::WatchlistId)
            .from(lineup_watchlists::Entity)
            .and_where(
                lineup_watchlists::Column::LineupId.is_in(self.custom_lineup_ids.iter().copied()),
            )
            .to_owned();
        let next_media_type = next_unwatched_media_type();
        Expr::case(
            Expr::col((watchlists::Entity, watchlists::Column::Id)).in_subquery(members),
            next_media_type.clone().is_not_null(),
        )
        .finally(
            next_media_type.is_in(
                self.media_types
                    .iter()
                    .map(|media_type| media_type.as_str()),
            ),
        )
        .into()
    }
}
