pub(super) use super::memberships::{
    custom_lineup_member_watchlists, custom_lineup_overview_counts, eligible_watchlist_condition,
    memberships, memberships_for_lineup, replace_members,
};
use super::{LineupReference, SystemLineupKey};
use crate::database::entities::lineup_kind::LineupKind;
use crate::database::entities::{lineups, watchlists};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbErr,
    EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, Set, SqliteTransactionMode,
    TransactionOptions, TransactionTrait,
    sea_query::{CaseStatement, Expr, ExprTrait},
};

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

pub(super) fn immediate() -> TransactionOptions {
    TransactionOptions {
        sqlite_transaction_mode: Some(SqliteTransactionMode::Immediate),
        ..TransactionOptions::default()
    }
}

pub(super) fn has_all_system_lineups(configured: &[StoredLineup]) -> bool {
    let mut count = 0usize;
    for entry in configured {
        if let StoredLineup::System { .. } = entry {
            count += 1;
        }
    }
    count == SystemLineupKey::ALL.len()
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
        .map(decode_lineup)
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
    watchlist_ids: &[i64],
) -> Result<u64, DbErr> {
    if watchlist_ids.is_empty() {
        return Ok(0);
    }
    watchlists::Entity::find()
        .filter(watchlists::Column::Id.is_in(watchlist_ids.iter().copied()))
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

pub(super) async fn delete_lineup_row<C: ConnectionTrait>(
    connection: &C,
    id: i64,
) -> Result<(), DbErr> {
    lineups::Entity::delete_by_id(id).exec(connection).await?;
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

fn decode_lineup(stored: lineups::Model) -> Result<StoredLineup, DbErr> {
    match (stored.kind, stored.system_key) {
        (LineupKind::System, Some(key)) => Ok(StoredLineup::System {
            identity: stored,
            system_key: key,
        }),
        (LineupKind::Custom, None) => Ok(StoredLineup::Custom { identity: stored }),
        (kind, _) => Err(DbErr::Custom(format!(
            "Unsupported lineup kind/system_key combination: {kind:?}"
        ))),
    }
}
