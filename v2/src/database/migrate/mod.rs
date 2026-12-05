//! V2-owned SeaORM migrations. The baseline matches the post-Drizzle-0012 schema.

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

/// Apply pending migrations, stamping the baseline when the live schema already matches.
pub async fn run(database: &DatabaseConnection) -> Result<(), DbErr> {
    Migrator::install(database).await?;
    let pending = Migrator::get_pending_migrations(database).await?;
    if pending.is_empty() {
        return Ok(());
    }
    if schema_already_baselined(database).await? {
        for migration in pending {
            stamp(database, migration.name()).await?;
        }
        return Ok(());
    }
    if has_application_tables(database).await? {
        return Err(DbErr::Custom(
            "Database schema does not match the v2 baseline and cannot be stamped".into(),
        ));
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

async fn has_application_tables(database: &DatabaseConnection) -> Result<bool, DbErr> {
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
    Ok(row.try_get::<i64>("", "total")? > 0)
}

async fn schema_already_baselined(database: &DatabaseConnection) -> Result<bool, DbErr> {
    if !has_application_tables(database).await? {
        return Ok(false);
    }
    match super::validate_schema(database).await {
        Ok(()) => Ok(true),
        Err(_) => Ok(false),
    }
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
        super::super::validate_schema(&database).await.unwrap();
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
