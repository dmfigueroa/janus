//! SQLite persistence for custom-lineup watchlist memberships and eligibility aggregates.

use crate::database::entities::{lineup_watchlists, watchlists};
use crate::features::watchlists::storage::has_unwatched_subquery;
use crate::features::watchlists::{CooldownCutoff, WatchlistRecord};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QuerySelect, Set,
    sea_query::{Alias, Asterisk, CaseStatement, Condition, Expr, ExprTrait, Func, Query},
};
use std::collections::{HashMap, HashSet};

pub(super) async fn memberships<C: ConnectionTrait>(
    database: &C,
) -> Result<HashMap<i64, HashSet<i64>>, DbErr> {
    let rows = lineup_watchlists::Entity::find().all(database).await?;
    let mut grouped: HashMap<i64, HashSet<i64>> = HashMap::new();
    for membership in rows {
        grouped
            .entry(membership.lineup_id)
            .or_default()
            .insert(membership.watchlist_id);
    }
    Ok(grouped)
}

pub(super) async fn memberships_for_lineup<C: ConnectionTrait>(
    database: &C,
    lineup_id: i64,
) -> Result<Vec<i64>, DbErr> {
    lineup_watchlists::Entity::find()
        .select_only()
        .column(lineup_watchlists::Column::WatchlistId)
        .filter(lineup_watchlists::Column::LineupId.eq(lineup_id))
        .into_tuple::<i64>()
        .all(database)
        .await
}

pub(super) async fn custom_lineup_member_watchlists<C: ConnectionTrait>(
    database: &C,
    lineup_id: i64,
    eligible_cutoff: Option<&CooldownCutoff>,
) -> Result<Vec<WatchlistRecord>, DbErr> {
    let members = Query::select()
        .column(lineup_watchlists::Column::WatchlistId)
        .from(lineup_watchlists::Entity)
        .and_where(lineup_watchlists::Column::LineupId.eq(lineup_id))
        .to_owned();
    let mut query = watchlists::Entity::find()
        .filter(Expr::col((watchlists::Entity, watchlists::Column::Id)).in_subquery(members));
    if let Some(cutoff) = eligible_cutoff {
        query = query.filter(eligible_watchlist_condition(cutoff));
    }
    query.all(database).await
}

pub(super) fn eligible_watchlist_condition(cutoff: &CooldownCutoff) -> Condition {
    Condition::all()
        .add(Expr::col((watchlists::Entity, watchlists::Column::PausedAt)).is_null())
        .add(cutoff.admits())
        .add(Expr::exists(has_unwatched_subquery()))
}

pub(super) async fn custom_lineup_overview_counts<C: ConnectionTrait>(
    database: &C,
    cutoff: &CooldownCutoff,
) -> Result<HashMap<i64, (usize, usize)>, DbErr> {
    let eligible_case = CaseStatement::new()
        .case(eligible_watchlist_condition(cutoff), 1_i64)
        .finally(0_i64);

    let select = Query::select()
        .column((
            lineup_watchlists::Entity,
            lineup_watchlists::Column::LineupId,
        ))
        .expr_as(Func::count(Expr::col(Asterisk)), Alias::new("configured"))
        .expr_as(Func::sum(eligible_case), Alias::new("eligible"))
        .from(lineup_watchlists::Entity)
        .inner_join(
            watchlists::Entity,
            Expr::col((watchlists::Entity, watchlists::Column::Id)).equals((
                lineup_watchlists::Entity,
                lineup_watchlists::Column::WatchlistId,
            )),
        )
        .group_by_col((
            lineup_watchlists::Entity,
            lineup_watchlists::Column::LineupId,
        ))
        .to_owned();

    let mut counts = HashMap::new();
    for row in database.query_all(&select).await? {
        let lineup_id: i64 = row.try_get_by_index(0)?;
        let configured: i64 = row.try_get_by_index(1)?;
        let eligible: i64 = row.try_get_by_index(2)?;
        counts.insert(lineup_id, (configured as usize, eligible as usize));
    }
    Ok(counts)
}

pub(super) async fn replace_members<C: ConnectionTrait>(
    connection: &C,
    lineup_id: i64,
    watchlist_ids: &[i64],
    delete_existing: bool,
) -> Result<(), DbErr> {
    if delete_existing {
        lineup_watchlists::Entity::delete_many()
            .filter(lineup_watchlists::Column::LineupId.eq(lineup_id))
            .exec(connection)
            .await?;
    }
    if !watchlist_ids.is_empty() {
        let models = watchlist_ids
            .iter()
            .map(|&watchlist_id| lineup_watchlists::ActiveModel {
                lineup_id: Set(lineup_id),
                watchlist_id: Set(watchlist_id),
            });
        lineup_watchlists::Entity::insert_many(models)
            .exec_without_returning(connection)
            .await?;
    }
    Ok(())
}
