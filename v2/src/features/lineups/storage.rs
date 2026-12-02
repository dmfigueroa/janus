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

fn statement(sql: &str, values: Vec<Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Sqlite, sql, values)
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
    for (rank, (key, name)) in SystemLineupKey::DEFAULTS.into_iter().enumerate() {
        connection
            .execute_raw(statement(
                "INSERT INTO lineups (kind, system_key, name, enabled, rank) \
                 VALUES ('system', ?, ?, 1, ?) \
                 ON CONFLICT(system_key) DO NOTHING",
                vec![key.as_str().into(), name.into(), (rank as i64).into()],
            ))
            .await?;
    }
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

pub(super) async fn existing_watchlist_count<C: ConnectionTrait>(
    connection: &C,
    watchlist_ids: &[i64],
) -> Result<usize, DbErr> {
    if watchlist_ids.is_empty() {
        return Ok(0);
    }
    let placeholders = vec!["?"; watchlist_ids.len()].join(", ");
    let sql = format!("SELECT COUNT(*) AS total FROM watchlists WHERE id IN ({placeholders})");
    let values = watchlist_ids.iter().copied().map(Value::from).collect();
    let row = connection.query_one_raw(statement(&sql, values)).await?;
    let total = row
        .map(|record| record.try_get::<i64>("", "total"))
        .transpose()?
        .unwrap_or(0);
    Ok(total.max(0) as usize)
}

pub(super) async fn insert_custom_lineup<C: ConnectionTrait>(
    connection: &C,
    name: &str,
    rank: i64,
) -> Result<i64, DbErr> {
    let row = connection
        .query_one_raw(statement(
            "INSERT INTO lineups (kind, name, rank) VALUES ('custom', ?, ?) RETURNING id",
            vec![name.into(), rank.into()],
        ))
        .await?
        .ok_or_else(|| DbErr::Custom("Lineup insert returned no id".into()))?;
    row.try_get::<i64>("", "id")
}

pub(super) async fn update_lineup_fields<C: ConnectionTrait>(
    connection: &C,
    id: i64,
    name: Option<&str>,
    enabled: Option<bool>,
) -> Result<(), DbErr> {
    let mut assignments = Vec::new();
    let mut values: Vec<Value> = Vec::new();
    if let Some(name) = name {
        assignments.push("name = ?");
        values.push(name.into());
    }
    if let Some(enabled) = enabled {
        assignments.push("enabled = ?");
        values.push(i64::from(enabled).into());
    }
    if assignments.is_empty() {
        return Ok(());
    }
    values.push(id.into());
    let sql = format!("UPDATE lineups SET {} WHERE id = ?", assignments.join(", "));
    connection.execute_raw(statement(&sql, values)).await?;
    Ok(())
}

pub(super) async fn replace_members<C: ConnectionTrait>(
    connection: &C,
    lineup_id: i64,
    watchlist_ids: &[i64],
) -> Result<(), DbErr> {
    connection
        .execute_raw(statement(
            "DELETE FROM lineup_watchlists WHERE lineup_id = ?",
            vec![lineup_id.into()],
        ))
        .await?;
    for &watchlist_id in watchlist_ids {
        connection
            .execute_raw(statement(
                "INSERT INTO lineup_watchlists (lineup_id, watchlist_id) VALUES (?, ?)",
                vec![lineup_id.into(), watchlist_id.into()],
            ))
            .await?;
    }
    Ok(())
}

pub(super) async fn delete_lineup_row<C: ConnectionTrait>(
    connection: &C,
    id: i64,
) -> Result<(), DbErr> {
    connection
        .execute_raw(statement(
            "DELETE FROM lineups WHERE id = ?",
            vec![id.into()],
        ))
        .await?;
    Ok(())
}

pub(super) async fn set_lineup_rank<C: ConnectionTrait>(
    connection: &C,
    id: i64,
    rank: i64,
) -> Result<(), DbErr> {
    connection
        .execute_raw(statement(
            "UPDATE lineups SET rank = ? WHERE id = ?",
            vec![rank.into(), id.into()],
        ))
        .await?;
    Ok(())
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
