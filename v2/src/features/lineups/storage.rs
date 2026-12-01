use super::{LineupIdentity, SystemLineupKey};
use sea_orm::{
    ConnectionTrait, DatabaseConnection, DbBackend, DbErr, QueryResult, SqliteTransactionMode,
    Statement, TransactionOptions, TransactionTrait, Value,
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

fn statement(sql: &str, values: Vec<Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Sqlite, sql, values)
}

fn immediate() -> TransactionOptions {
    TransactionOptions {
        sqlite_transaction_mode: Some(SqliteTransactionMode::Immediate),
        ..TransactionOptions::default()
    }
}

/// Inserts missing automatic lineups once in v1's default rank order, skipping
/// any write transaction when all five system keys already exist.
pub(super) async fn ensure_system_lineups_seeded(
    database: &DatabaseConnection,
) -> Result<(), DbErr> {
    if system_defaults_present(database).await? {
        return Ok(());
    }
    let transaction = database.begin_with_options(immediate()).await?;
    for (rank, (key, name)) in SystemLineupKey::DEFAULTS.into_iter().enumerate() {
        transaction
            .execute_raw(statement(
                "INSERT INTO lineups (kind, system_key, name, enabled, rank) \
                 VALUES ('system', ?, ?, 1, ?) \
                 ON CONFLICT(system_key) DO NOTHING",
                vec![key.as_str().into(), name.into(), (rank as i64).into()],
            ))
            .await?;
    }
    transaction.commit().await
}

async fn system_defaults_present<C: ConnectionTrait>(database: &C) -> Result<bool, DbErr> {
    let rows = database
        .query_all_raw(statement(
            "SELECT system_key FROM lineups WHERE system_key IS NOT NULL",
            vec![],
        ))
        .await?;
    let mut keys = HashSet::with_capacity(rows.len());
    for row in rows {
        let raw = row.try_get::<String>("", "system_key")?;
        keys.insert(SystemLineupKey::from_stored(&raw)?);
    }
    Ok(SystemLineupKey::ALL.iter().all(|key| keys.contains(key)))
}

pub(super) async fn configured_lineups<C: ConnectionTrait>(
    database: &C,
) -> Result<Vec<StoredLineup>, DbErr> {
    database
        .query_all_raw(statement(
            "SELECT id, kind, system_key, name, enabled, rank \
             FROM lineups ORDER BY rank ASC, id ASC",
            vec![],
        ))
        .await?
        .iter()
        .map(decode_lineup)
        .collect()
}

pub(super) async fn memberships<C: ConnectionTrait>(
    database: &C,
) -> Result<HashMap<i64, HashSet<i64>>, DbErr> {
    let rows = database
        .query_all_raw(statement(
            "SELECT lineup_id, watchlist_id FROM lineup_watchlists",
            vec![],
        ))
        .await?;
    let mut grouped: HashMap<i64, HashSet<i64>> = HashMap::new();
    for row in rows {
        let lineup_id = row.try_get::<i64>("", "lineup_id")?;
        let watchlist_id = row.try_get::<i64>("", "watchlist_id")?;
        grouped.entry(lineup_id).or_default().insert(watchlist_id);
    }
    Ok(grouped)
}

fn decode_lineup(row: &QueryResult) -> Result<StoredLineup, DbErr> {
    let id = row.try_get::<i64>("", "id")?;
    if id <= 0 {
        return Err(DbErr::Custom(format!("Unsupported lineup id: {id}")));
    }
    let kind = row.try_get::<String>("", "kind")?;
    let system_key = row.try_get::<Option<String>>("", "system_key")?;
    let name = row.try_get::<String>("", "name")?;
    let enabled = match row.try_get::<i64>("", "enabled")? {
        0 => false,
        1 => true,
        other => {
            return Err(DbErr::Custom(format!(
                "Unsupported lineup enabled value: {other}"
            )));
        }
    };
    let rank = row.try_get::<i64>("", "rank")?;
    let identity = LineupIdentity {
        id,
        name,
        enabled,
        rank,
    };
    match (kind.as_str(), system_key) {
        ("system", Some(key)) => Ok(StoredLineup::System {
            identity,
            system_key: SystemLineupKey::from_stored(&key)?,
        }),
        ("custom", None) => Ok(StoredLineup::Custom { identity }),
        _ => Err(DbErr::Custom(format!(
            "Unsupported lineup kind/system_key combination: {kind}"
        ))),
    }
}
