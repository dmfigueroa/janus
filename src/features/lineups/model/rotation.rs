use super::SystemLineupKey;
use crate::database::entities::{lineup_watchlists, lineups, watchlists};
use crate::features::watchlists::{
    CooldownCutoff, MediaType, NEXT_MEDIA_TYPE, select_rotating_watchlists,
};
use sea_orm::{
    ConnectionTrait, DbErr,
    sea_query::{
        Alias, Asterisk, CaseStatement, CommonTableExpression, Condition, Expr, ExprTrait, Func,
        Order, Query, WindowStatement,
    },
};
use std::collections::HashMap;

#[derive(Default, Debug)]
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
        let rotating = Alias::new("rotating");
        let lineup_id = (lineups::Entity, lineups::Column::Id);
        let watchlist_id = (rotating.clone(), watchlists::Column::Id);
        let next_media = Expr::col((rotating.clone(), Alias::new(NEXT_MEDIA_TYPE)));
        let sys_case = MediaType::ALL
            .into_iter()
            .fold(CaseStatement::new(), |case, media_type| {
                case.case(
                    next_media.clone().eq(media_type.as_str()),
                    SystemLineupKey::for_media_type(media_type).as_str(),
                )
            });
        let custom_exists = Query::select()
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
                .equals(watchlist_id.clone()),
            )
            .to_owned();
        let sys_key = Expr::col((lineups::Entity, lineups::Column::SystemKey));
        let join = Condition::all().add(next_media.is_not_null()).add(
            Condition::any()
                .add(sys_key.clone().eq(sys_case))
                .add(sys_key.is_null().and(Expr::exists(custom_exists))),
        );
        let mut order_window = WindowStatement::partition_by(lineup_id);
        for column in [
            watchlists::Column::LastWatchedAt,
            watchlists::Column::CreatedAt,
            watchlists::Column::Id,
        ] {
            order_window.order_by((rotating.clone(), column), Order::Asc);
        }
        let queued = Query::select()
            .expr_as(Expr::col(lineup_id), Alias::new("lineup_id"))
            .expr_as(Expr::col(watchlist_id), Alias::new("watchlist_id"))
            .expr_window_as(
                Func::count(Expr::col(Asterisk)),
                WindowStatement::partition_by(lineup_id),
                Alias::new("eligible_count"),
            )
            .expr_window_as(
                Func::cust("row_number"),
                order_window,
                Alias::new("position"),
            )
            .from(lineups::Entity)
            .inner_join(rotating.clone(), join)
            .and_where(Expr::col((lineups::Entity, lineups::Column::Enabled)).eq(true))
            .to_owned();
        let cte = CommonTableExpression::new()
            .table_name(rotating)
            .query(select_rotating_watchlists(cutoff))
            .materialized(true)
            .to_owned();
        let query = Query::select()
            .columns([
                Alias::new("lineup_id"),
                Alias::new("watchlist_id"),
                Alias::new("eligible_count"),
            ])
            .from_subquery(queued, Alias::new("queued"))
            .and_where(Expr::col(Alias::new("position")).lte(limit as i64))
            .order_by(Alias::new("lineup_id"), Order::Asc)
            .order_by(Alias::new("position"), Order::Asc)
            .to_owned()
            .with(Query::with().cte(cte).to_owned());
        let mut queues = HashMap::<i64, Self>::new();
        for row in database.query_all(&query).await? {
            let queue = queues.entry(row.try_get("", "lineup_id")?).or_default();
            queue.eligible_count = row.try_get::<i64>("", "eligible_count")? as usize;
            queue.watchlist_ids.push(row.try_get("", "watchlist_id")?);
        }
        Ok(queues)
    }
}
