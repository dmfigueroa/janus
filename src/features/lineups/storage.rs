use super::{LineupReference, SystemLineupKey};
use crate::database::entities::{lineup_kind::LineupKind, lineup_watchlists, lineups, watchlists};
use crate::features::watchlists::storage::{has_unwatched_subquery, immediate};
use crate::features::watchlists::{CooldownCutoff, WatchlistRecord};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbErr,
    EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, Set, TransactionTrait,
    sea_query::{Alias, Asterisk, CaseStatement, Condition, Expr, ExprTrait, Func, Query},
};
use std::collections::{HashMap, HashSet};

pub(super) enum StoredLineup {
    System {
        identity: lineups::Model,
        system_key: SystemLineupKey,
    },
    Custom {
        identity: lineups::Model,
    },
}

impl StoredLineup {
    pub(super) fn identity(&self) -> &lineups::Model {
        match self {
            Self::System { identity, .. } | Self::Custom { identity } => identity,
        }
    }
    pub(super) fn is_system(&self) -> bool {
        matches!(self, Self::System { .. })
    }
    pub(super) fn reference(&self) -> LineupReference {
        match self {
            Self::System { system_key, .. } => LineupReference::System(*system_key),
            Self::Custom { identity } => LineupReference::Custom(identity.id),
        }
    }
}

pub(super) fn has_all_system_lineups(configured: &[StoredLineup]) -> bool {
    configured.iter().filter(|entry| entry.is_system()).count() == SystemLineupKey::ALL.len()
}

pub(super) async fn seed_system_lineups_in<C: ConnectionTrait>(
    connection: &C,
) -> Result<(), DbErr> {
    let models = SystemLineupKey::DEFAULTS
        .into_iter()
        .zip(0_i64..)
        .map(|((key, name), rank)| lineups::ActiveModel {
            kind: Set(LineupKind::System),
            system_key: Set(Some(key)),
            name: Set(name.to_owned()),
            enabled: Set(true),
            rank: Set(rank),
            ..Default::default()
        });
    lineups::Entity::insert_many(models)
        .on_conflict_do_nothing_on([lineups::Column::SystemKey])
        .exec_without_returning(connection)
        .await?;
    Ok(())
}

pub(super) async fn begin_seeded_read(
    database: &DatabaseConnection,
) -> Result<(DatabaseTransaction, Vec<StoredLineup>), DbErr> {
    let transaction = database.begin().await?;
    let configured = configured_lineups(&transaction).await?;
    if has_all_system_lineups(&configured) {
        return Ok((transaction, configured));
    }
    drop(transaction);
    let write_transaction = database.begin_with_options(immediate()).await?;
    seed_system_lineups_in(&write_transaction).await?;
    write_transaction.commit().await?;
    let transaction = database.begin().await?;
    let configured = configured_lineups(&transaction).await?;
    Ok((transaction, configured))
}

pub(super) async fn configured_lineups<C: ConnectionTrait>(
    database: &C,
) -> Result<Vec<StoredLineup>, DbErr> {
    lineups::Entity::find()
        .order_by_asc(lineups::Column::Rank)
        .order_by_asc(lineups::Column::Id)
        .all(database)
        .await?
        .into_iter()
        .map(|stored| match (stored.kind, stored.system_key) {
            (LineupKind::System, Some(system_key)) => Ok(StoredLineup::System {
                identity: stored,
                system_key,
            }),
            (LineupKind::Custom, None) => Ok(StoredLineup::Custom { identity: stored }),
            (kind, _) => Err(DbErr::Custom(format!(
                "Unsupported lineup kind/system_key combination: {kind:?}"
            ))),
        })
        .collect()
}

pub(super) async fn custom_lineup_by_id<C: ConnectionTrait>(
    database: &C,
    id: i64,
) -> Result<Option<lineups::Model>, DbErr> {
    if id <= 0 {
        return Ok(None);
    }
    lineups::Entity::find_by_id(id)
        .filter(lineups::Column::Kind.eq(LineupKind::Custom))
        .one(database)
        .await
}

pub(super) async fn existing_watchlist_count<C: ConnectionTrait>(
    connection: &C,
    ids: &[i64],
) -> Result<u64, DbErr> {
    if ids.is_empty() {
        return Ok(0);
    }
    watchlists::Entity::find()
        .filter(watchlists::Column::Id.is_in(ids.iter().copied()))
        .count(connection)
        .await
}

pub(super) async fn insert_custom_lineup<C: ConnectionTrait>(
    connection: &C,
    name: &str,
    rank: i64,
) -> Result<i64, DbErr> {
    let inserted = lineups::ActiveModel {
        kind: Set(LineupKind::Custom),
        name: Set(name.to_owned()),
        rank: Set(rank),
        ..Default::default()
    }
    .insert(connection)
    .await?;
    Ok(inserted.id)
}

pub(super) async fn update_lineup_fields<C: ConnectionTrait>(
    connection: &C,
    id: i64,
    name: Option<&str>,
    enabled: Option<bool>,
) -> Result<(), DbErr> {
    if name.is_none() && enabled.is_none() {
        return Ok(());
    }
    let mut update = lineups::Entity::update_many().filter(lineups::Column::Id.eq(id));
    if let Some(name) = name {
        update = update.col_expr(lineups::Column::Name, Expr::val(name));
    }
    if let Some(enabled) = enabled {
        update = update.col_expr(lineups::Column::Enabled, Expr::val(enabled));
    }
    update.exec(connection).await?;
    Ok(())
}

pub(super) async fn set_lineup_ranks<C: ConnectionTrait>(
    connection: &C,
    updates: &[(i64, i64)],
) -> Result<(), DbErr> {
    if updates.is_empty() {
        return Ok(());
    }
    let rank_case = updates
        .iter()
        .fold(CaseStatement::new(), |case, &(id, rank)| {
            case.case(Expr::col(lineups::Column::Id).eq(id), rank)
        });
    lineups::Entity::update_many()
        .col_expr(lineups::Column::Rank, rank_case.into())
        .filter(lineups::Column::Id.is_in(updates.iter().map(|&(id, _)| id)))
        .exec(connection)
        .await?;
    Ok(())
}

pub(super) async fn memberships<C: ConnectionTrait>(
    database: &C,
) -> Result<HashMap<i64, HashSet<i64>>, DbErr> {
    let mut grouped: HashMap<i64, HashSet<i64>> = HashMap::new();
    for membership in lineup_watchlists::Entity::find().all(database).await? {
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

pub(super) fn eligible_watchlist_condition(cutoff: &CooldownCutoff) -> Condition {
    Condition::all()
        .add(Expr::col((watchlists::Entity, watchlists::Column::PausedAt)).is_null())
        .add(cutoff.admits())
        .add(Expr::exists(has_unwatched_subquery()))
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
        counts.insert(
            row.try_get_by_index(0)?,
            (
                row.try_get_by_index::<i64>(1)? as usize,
                row.try_get_by_index::<i64>(2)? as usize,
            ),
        );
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
