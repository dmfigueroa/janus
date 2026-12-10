use super::{LineupIdentity, SystemLineupKey};
use crate::database::entities::{lineup_watchlists, lineups, watchlists};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, DbErr, EntityTrait,
    PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, Set, SqliteTransactionMode,
    TransactionOptions, TransactionTrait, sea_query::Expr,
};
use std::collections::{HashMap, HashSet};

pub(super) enum StoredLineup {
    System {
        identity: LineupIdentity,
        system_key: SystemLineupKey,
    },
    Custom {
        identity: LineupIdentity,
    },
}

impl StoredLineup {
    pub(super) fn identity(&self) -> &LineupIdentity {
        match self {
            Self::System { identity, .. } | Self::Custom { identity } => identity,
        }
    }

    pub(super) fn is_system(&self) -> bool {
        matches!(self, Self::System { .. })
    }
}

pub(super) fn immediate() -> TransactionOptions {
    TransactionOptions {
        sqlite_transaction_mode: Some(SqliteTransactionMode::Immediate),
        ..TransactionOptions::default()
    }
}

pub(super) async fn seed_system_lineups_in<C: ConnectionTrait>(
    connection: &C,
) -> Result<(), DbErr> {
    let models = SystemLineupKey::DEFAULTS
        .into_iter()
        .enumerate()
        .map(|(rank, (key, name))| lineups::ActiveModel {
            kind: Set("system".to_owned()),
            system_key: Set(Some(key.as_str().to_owned())),
            name: Set(name.to_owned()),
            enabled: Set(true),
            rank: Set(rank as i64),
            ..Default::default()
        });
    lineups::Entity::insert_many(models)
        .on_conflict_do_nothing_on([lineups::Column::SystemKey])
        .exec_without_returning(connection)
        .await?;
    Ok(())
}

pub(super) async fn ensure_system_lineups_seeded(
    database: &DatabaseConnection,
) -> Result<(), DbErr> {
    if system_defaults_present(database).await? {
        return Ok(());
    }
    let transaction = database.begin_with_options(immediate()).await?;
    seed_system_lineups_in(&transaction).await?;
    transaction.commit().await
}

async fn system_defaults_present<C: ConnectionTrait>(database: &C) -> Result<bool, DbErr> {
    let rows: Vec<Option<String>> = lineups::Entity::find()
        .select_only()
        .column(lineups::Column::SystemKey)
        .filter(lineups::Column::SystemKey.is_not_null())
        .into_tuple()
        .all(database)
        .await?;
    let mut keys = HashSet::with_capacity(rows.len());
    for raw in rows.into_iter().flatten() {
        keys.insert(SystemLineupKey::from_stored(&raw)?);
    }
    Ok(SystemLineupKey::ALL.iter().all(|key| keys.contains(key)))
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
        .map(decode_lineup)
        .collect()
}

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

pub(super) async fn existing_watchlist_count<C: ConnectionTrait>(
    connection: &C,
    watchlist_ids: &[i64],
) -> Result<usize, DbErr> {
    if watchlist_ids.is_empty() {
        return Ok(0);
    }
    let total = watchlists::Entity::find()
        .filter(watchlists::Column::Id.is_in(watchlist_ids.iter().copied()))
        .count(connection)
        .await?;
    Ok(total as usize)
}

pub(super) async fn insert_custom_lineup<C: ConnectionTrait>(
    connection: &C,
    name: &str,
    rank: i64,
) -> Result<i64, DbErr> {
    let inserted = lineups::ActiveModel {
        kind: Set("custom".to_owned()),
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

pub(super) async fn replace_members<C: ConnectionTrait>(
    connection: &C,
    lineup_id: i64,
    watchlist_ids: &[i64],
) -> Result<(), DbErr> {
    lineup_watchlists::Entity::delete_many()
        .filter(lineup_watchlists::Column::LineupId.eq(lineup_id))
        .exec(connection)
        .await?;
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

pub(super) async fn delete_lineup_row<C: ConnectionTrait>(
    connection: &C,
    id: i64,
) -> Result<(), DbErr> {
    lineups::Entity::delete_by_id(id).exec(connection).await?;
    Ok(())
}

pub(super) async fn set_lineup_rank<C: ConnectionTrait>(
    connection: &C,
    id: i64,
    rank: i64,
) -> Result<(), DbErr> {
    lineups::Entity::update_many()
        .col_expr(lineups::Column::Rank, Expr::val(rank))
        .filter(lineups::Column::Id.eq(id))
        .exec(connection)
        .await?;
    Ok(())
}

fn decode_lineup(stored: lineups::Model) -> Result<StoredLineup, DbErr> {
    if stored.id <= 0 {
        return Err(DbErr::Custom(format!(
            "Unsupported lineup id: {}",
            stored.id
        )));
    }
    let identity = LineupIdentity {
        id: stored.id,
        name: stored.name,
        enabled: stored.enabled,
        rank: stored.rank,
    };
    match (stored.kind.as_str(), stored.system_key) {
        ("system", Some(key)) => Ok(StoredLineup::System {
            identity,
            system_key: SystemLineupKey::from_stored(&key)?,
        }),
        ("custom", None) => Ok(StoredLineup::Custom { identity }),
        (kind, _) => Err(DbErr::Custom(format!(
            "Unsupported lineup kind/system_key combination: {kind}"
        ))),
    }
}
