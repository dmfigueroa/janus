use super::SystemLineupKey;
use crate::database::entities::{lineup_watchlists, lineups, watchlists};
use crate::features::watchlists::{
    CooldownCutoff, MediaType, NEXT_MEDIA_TYPE, select_rotating_watchlists,
};
use sea_orm::{
    ConnectionTrait, DbErr, QueryResult,
    sea_query::{
        Alias, Asterisk, CaseStatement, CommonTableExpression, Condition, Expr, ExprTrait, Func,
        Order, Query, SelectStatement, WindowStatement, WithQuery,
    },
};
use std::collections::HashMap;

#[derive(Default, Debug)]
pub struct RotationQueue {
    pub eligible_count: usize,
    pub watchlist_ids: Vec<i64>,
}

impl RotationQueue {
    pub async fn load_all<C: ConnectionTrait>(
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
        .and_where(Expr::col((lineups::Entity, lineups::Column::Enabled)).eq(true))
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
