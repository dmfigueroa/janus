use super::SystemLineupKey;
use super::storage::StoredLineup;
use crate::database::entities::{lineup_watchlists, lineups, watchlists};
use crate::features::watchlists::{
    CooldownCutoff, MediaType, NEXT_MEDIA_TYPE, next_unwatched_media_type, rotating_watchlists,
};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr,
    sea_query::{
        Alias, Asterisk, CaseStatement, CommonTableExpression, Condition, Expr, ExprTrait, Func,
        Order, Query, WindowStatement,
    },
};
use std::collections::HashMap;

/// A lineup's eligible watchlist count and its first eligible watchlists in
/// rotation order.
#[derive(Default)]
pub(super) struct RotationQueue {
    pub(super) eligible_count: usize,
    pub(super) watchlist_ids: Vec<i64>,
}

/// Queues by lineup id, each holding at most `limit` watchlist ids. Lineups
/// without eligible watchlists are absent. Eligibility must match `rank_lineup`.
pub(super) async fn rotation_queues<C: ConnectionTrait>(
    database: &C,
    cutoff: &CooldownCutoff,
    limit: usize,
) -> Result<HashMap<i64, RotationQueue>, DbErr> {
    let rotating = Alias::new("rotating");
    let lineup_id = (lineups::Entity, lineups::Column::Id);
    let watchlist_id = (rotating.clone(), watchlists::Column::Id);
    let next_media_type = Expr::col((rotating.clone(), Alias::new(NEXT_MEDIA_TYPE)));
    let system_key = MediaType::ALL
        .into_iter()
        .fold(CaseStatement::new(), |case, media_type| {
            case.case(
                next_media_type.clone().eq(media_type.as_str()),
                SystemLineupKey::for_media_type(media_type).as_str(),
            )
        });
    let membership = Query::select()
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
    let lineup_system_key = Expr::col((lineups::Entity, lineups::Column::SystemKey));
    let eligible = Condition::all().add(next_media_type.is_not_null()).add(
        Condition::any()
            .add(lineup_system_key.clone().eq(system_key))
            .add(lineup_system_key.is_null().and(Expr::exists(membership))),
    );
    let mut rotation_order = WindowStatement::partition_by(lineup_id);
    for column in [
        watchlists::Column::LastWatchedAt,
        watchlists::Column::CreatedAt,
        watchlists::Column::Id,
    ] {
        rotation_order.order_by((rotating.clone(), column), Order::Asc);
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
            rotation_order,
            Alias::new("position"),
        )
        .from(lineups::Entity)
        .inner_join(rotating.clone(), eligible)
        .to_owned();
    let rotating_cte = CommonTableExpression::new()
        .table_name(rotating)
        .query(rotating_watchlists(cutoff))
        .materialized(true)
        .to_owned();
    let select = Query::select()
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
        .with(Query::with().cte(rotating_cte).to_owned());
    let mut queues = HashMap::<i64, RotationQueue>::new();
    for row in database.query_all(&select).await? {
        let queue = queues.entry(row.try_get("", "lineup_id")?).or_default();
        queue.eligible_count = row.try_get::<i64>("", "eligible_count")? as usize;
        queue.watchlist_ids.push(row.try_get("", "watchlist_id")?);
    }
    Ok(queues)
}

/// The lineups whose eligible watchlists [`first_eligible`] collects.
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
    /// Matches an enclosing `watchlists` row, which must expose `id` and
    /// `item_order_mode`, that some admitted lineup holds as eligible once it
    /// is unpaused and outside its cool-down.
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

/// Up to `limit` ids of watchlists eligible in any `admission` lineup, in
/// rotation order. Eligibility must match `rank_lineup`.
pub(super) async fn first_eligible<C: ConnectionTrait>(
    database: &C,
    cutoff: &CooldownCutoff,
    admission: &Admission,
    limit: usize,
) -> Result<Vec<i64>, DbErr> {
    // The LIMIT keeps SQLite from flattening `candidates`, so the outer query
    // reads next items in rotation order and stops after `limit` matches.
    let mut candidates = Query::select();
    candidates
        .columns([
            watchlists::Column::Id,
            watchlists::Column::ItemOrderMode,
            watchlists::Column::LastWatchedAt,
            watchlists::Column::CreatedAt,
        ])
        .from(watchlists::Entity)
        .and_where(watchlists::Column::PausedAt.is_null())
        .cond_where(cutoff.admits())
        .limit(i64::MAX as u64);
    let mut select = Query::select();
    select
        .column((watchlists::Entity, watchlists::Column::Id))
        .and_where(admission.holds())
        .limit(limit as u64);
    for column in [
        watchlists::Column::LastWatchedAt,
        watchlists::Column::CreatedAt,
        watchlists::Column::Id,
    ] {
        candidates.order_by(column, Order::Asc);
        select.order_by((watchlists::Entity, column), Order::Asc);
    }
    select.from_subquery(candidates, watchlists::Entity);
    database
        .query_all(&select)
        .await?
        .iter()
        .map(|row| row.try_get_by_index(0))
        .collect()
}

/// Whether any `admission` lineup has an eligible watchlist. Eligibility must
/// match `rank_lineup`.
pub(super) async fn any_eligible<C: ConnectionTrait>(
    database: &C,
    cutoff: &CooldownCutoff,
    admission: &Admission,
) -> Result<bool, DbErr> {
    let select = Query::select()
        .expr(Expr::val(1))
        .from(watchlists::Entity)
        .and_where(watchlists::Column::PausedAt.is_null())
        .cond_where(cutoff.admits())
        .and_where(admission.holds())
        .limit(1)
        .to_owned();
    Ok(database.query_one(&select).await?.is_some())
}
