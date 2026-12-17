use super::SystemLineupKey;
use super::storage::StoredLineup;
use crate::database::entities::{lineup_watchlists, lineups, watchlists};
use crate::features::watchlists::{
    CooldownCutoff, MediaType, NEXT_MEDIA_TYPE, next_unwatched_media_type,
    select_rotating_watchlists,
};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, QueryResult,
    sea_query::{
        Alias, Asterisk, CaseStatement, CommonTableExpression, Condition, Expr, ExprTrait, Func,
        Order, Query, SelectStatement, WindowStatement, WithQuery,
    },
};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct RotationQueue {
    pub(super) eligible_count: usize,
    pub(super) watchlist_ids: Vec<i64>,
}

impl RotationQueue {
    pub(super) async fn load_all<C: ConnectionTrait>(
        database: &C,
        cutoff: &CooldownCutoff,
        limit: usize,
    ) -> Result<HashMap<i64, Self>, DbErr> {
        collect_queues(database.query_all(&select_queues(cutoff, limit)).await?)
    }
}

fn select_queues(cutoff: &CooldownCutoff, limit: usize) -> WithQuery {
    let rotating = Alias::new("rotating");
    Query::select()
        .columns([
            Alias::new("lineup_id"),
            Alias::new("watchlist_id"),
            Alias::new("eligible_count"),
        ])
        .from_subquery(select_queued(&rotating), Alias::new("queued"))
        .and_where(Expr::col(Alias::new("position")).lte(limit as i64))
        .order_by(Alias::new("lineup_id"), Order::Asc)
        .order_by(Alias::new("position"), Order::Asc)
        .to_owned()
        .with(
            Query::with()
                .cte(rotating_cte(&rotating, cutoff))
                .to_owned(),
        )
}

fn rotating_cte(rotating: &Alias, cutoff: &CooldownCutoff) -> CommonTableExpression {
    CommonTableExpression::new()
        .table_name(rotating.clone())
        .query(select_rotating_watchlists(cutoff))
        .materialized(true)
        .to_owned()
}

fn select_queued(rotating: &Alias) -> SelectStatement {
    let lineup_id = (lineups::Entity, lineups::Column::Id);
    let watchlist_id = (rotating.clone(), watchlists::Column::Id);
    Query::select()
        .expr_as(Expr::col(lineup_id), Alias::new("lineup_id"))
        .expr_as(Expr::col(watchlist_id.clone()), Alias::new("watchlist_id"))
        .expr_window_as(
            Func::count(Expr::col(Asterisk)),
            WindowStatement::partition_by(lineup_id),
            Alias::new("eligible_count"),
        )
        .expr_window_as(
            Func::cust("row_number"),
            rotation_order(rotating),
            Alias::new("position"),
        )
        .from(lineups::Entity)
        .inner_join(rotating.clone(), eligible_join(rotating))
        .to_owned()
}

fn eligible_join(rotating: &Alias) -> Condition {
    let next_media_type = Expr::col((rotating.clone(), Alias::new(NEXT_MEDIA_TYPE)));
    let lineup_system_key = Expr::col((lineups::Entity, lineups::Column::SystemKey));
    Condition::all().add(next_media_type.is_not_null()).add(
        Condition::any()
            .add(
                lineup_system_key
                    .clone()
                    .eq(system_key_for_next_media(rotating)),
            )
            .add(
                lineup_system_key
                    .is_null()
                    .and(Expr::exists(custom_membership(rotating))),
            ),
    )
}

fn system_key_for_next_media(rotating: &Alias) -> CaseStatement {
    let next_media_type = Expr::col((rotating.clone(), Alias::new(NEXT_MEDIA_TYPE)));
    MediaType::ALL
        .into_iter()
        .fold(CaseStatement::new(), |case, media_type| {
            case.case(
                next_media_type.clone().eq(media_type.as_str()),
                SystemLineupKey::for_media_type(media_type).as_str(),
            )
        })
}

fn custom_membership(rotating: &Alias) -> SelectStatement {
    let lineup_id = (lineups::Entity, lineups::Column::Id);
    let watchlist_id = (rotating.clone(), watchlists::Column::Id);
    Query::select()
        .expr(Expr::val(1))
        .from(lineup_watchlists::Entity)
        .and_where(
            Expr::col((
                lineup_watchlists::Entity,
                lineup_watchlists::Column::LineupId,
            ))
            .equals(lineup_id),
        )
        .and_where(
            Expr::col((
                lineup_watchlists::Entity,
                lineup_watchlists::Column::WatchlistId,
            ))
            .equals(watchlist_id),
        )
        .to_owned()
}

fn rotation_order(rotating: &Alias) -> WindowStatement {
    let mut window = WindowStatement::partition_by((lineups::Entity, lineups::Column::Id));
    for column in [
        watchlists::Column::LastWatchedAt,
        watchlists::Column::CreatedAt,
        watchlists::Column::Id,
    ] {
        window.order_by((rotating.clone(), column), Order::Asc);
    }
    window
}

fn collect_queues(rows: Vec<QueryResult>) -> Result<HashMap<i64, RotationQueue>, DbErr> {
    let mut queues = HashMap::<i64, RotationQueue>::new();
    for row in rows {
        let queue = queues.entry(row.try_get("", "lineup_id")?).or_default();
        queue.eligible_count = row.try_get::<i64>("", "eligible_count")? as usize;
        queue.watchlist_ids.push(row.try_get("", "watchlist_id")?);
    }
    Ok(queues)
}

#[derive(Default)]
pub(super) struct Admission {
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
    pub(super) async fn load_next_ids<C: ConnectionTrait>(
        &self,
        database: &C,
        cutoff: &CooldownCutoff,
        limit: usize,
    ) -> Result<Vec<i64>, DbErr> {
        database
            .query_all(&self.select_next_ids(cutoff, limit))
            .await?
            .iter()
            .map(|row| row.try_get_by_index(0))
            .collect()
    }

    pub(super) async fn has_eligible<C: ConnectionTrait>(
        &self,
        database: &C,
        cutoff: &CooldownCutoff,
    ) -> Result<bool, DbErr> {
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
        select.to_owned().with(Query::with().cte(cte).to_owned())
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
