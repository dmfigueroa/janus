mod m20251205_baseline;

use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, DbErr, Statement};
use sea_orm_migration::prelude::*;
use std::time::{SystemTime, UNIX_EPOCH};

struct Migrator;

impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![Box::new(m20251205_baseline::Migration)]
    }
}

const BASELINE_TABLE_COUNT: i64 = 4;

pub async fn run(database: &DatabaseConnection) -> Result<(), DbErr> {
    Migrator::install(database).await?;
    let pending = Migrator::get_pending_migrations(database).await?;
    if pending.is_empty() {
        return Ok(());
    }
    let applied = Migrator::get_applied_migrations(database).await?;
    if applied.is_empty() {
        match application_table_count(database).await? {
            0 => {}
            BASELINE_TABLE_COUNT => {
                stamp(database, m20251205_baseline::Migration.name()).await?;
            }
            _ => {
                return Err(DbErr::Custom(
                    "Database schema does not match the v2 baseline and cannot be stamped".into(),
                ));
            }
        }
    }
    Migrator::up(database, None).await
}

async fn stamp(database: &DatabaseConnection, version: &str) -> Result<(), DbErr> {
    let applied_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| DbErr::Custom(error.to_string()))?
        .as_secs() as i64;
    database
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "INSERT INTO seaql_migrations (version, applied_at) VALUES (?, ?)",
            [version.into(), applied_at.into()],
        ))
        .await?;
    Ok(())
}

async fn application_table_count(database: &DatabaseConnection) -> Result<i64, DbErr> {
    let row = database
        .query_one_raw(Statement::from_string(
            DbBackend::Sqlite,
            "SELECT COUNT(*) AS total FROM sqlite_master \
             WHERE type = 'table' AND name IN \
             ('watchlists','watchlist_items','lineups','lineup_watchlists')"
                .to_owned(),
        ))
        .await?
        .ok_or_else(|| DbErr::Custom("Missing sqlite_master count".into()))?;
    row.try_get::<i64>("", "total")
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::{ConnectOptions, Database};
    use std::{path::PathBuf, time::Duration};

    async fn connect(path: &std::path::Path) -> DatabaseConnection {
        let path = path.to_path_buf();
        let mut options = ConnectOptions::new("sqlite::memory:");
        options
            .max_connections(1)
            .min_connections(1)
            .connect_timeout(Duration::from_secs(5))
            .acquire_timeout(Duration::from_secs(5))
            .sqlx_logging(false)
            .map_sqlx_sqlite_opts(move |sqlite| {
                sqlite
                    .filename(&path)
                    .in_memory(false)
                    .create_if_missing(true)
                    .read_only(false)
                    .foreign_keys(true)
            });
        Database::connect(options).await.unwrap()
    }

    fn temp_db() -> PathBuf {
        std::env::temp_dir().join(format!(
            "janus-migrate-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[tokio::test]
    async fn empty_database_applies_baseline() {
        let path = temp_db();
        let database = connect(&path).await;
        run(&database).await.unwrap();
        assert_eq!(
            application_table_count(&database).await.unwrap(),
            BASELINE_TABLE_COUNT
        );
        let applied = Migrator::get_applied_migrations(&database).await.unwrap();
        assert_eq!(applied.len(), 1);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn matching_schema_is_stamped_without_recreate() {
        let path = temp_db();
        let database = connect(&path).await;
        database
            .execute_unprepared(include_str!("../baseline.sql"))
            .await
            .unwrap();
        run(&database).await.unwrap();
        run(&database).await.unwrap();
        let applied = Migrator::get_applied_migrations(&database).await.unwrap();
        assert_eq!(applied.len(), 1);
        let _ = std::fs::remove_file(&path);
    }
}
