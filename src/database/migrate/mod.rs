mod steps;

use sea_orm::{ActiveModelTrait, DatabaseConnection, DbErr, Set};
use sea_orm_migration::{prelude::*, seaql_migrations};
use std::time::{SystemTime, UNIX_EPOCH};

struct Migrator;

impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        steps::all()
    }
}

const BASELINE_TABLES: [&str; 4] = [
    "watchlists",
    "watchlist_items",
    "lineups",
    "lineup_watchlists",
];

pub async fn run(database: &DatabaseConnection) -> Result<(), DbErr> {
    Migrator::install(database).await?;
    if Migrator::get_pending_migrations(database).await?.is_empty() {
        return Ok(());
    }
    if Migrator::get_applied_migrations(database).await?.is_empty() {
        match application_table_count(database).await? {
            0 => {}
            count if count == BASELINE_TABLES.len() => {
                let applied_at = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_err(|error| DbErr::Custom(error.to_string()))?
                    .as_secs() as i64;
                seaql_migrations::ActiveModel {
                    version: Set(steps::BASELINE_NAME.to_owned()),
                    applied_at: Set(applied_at),
                }
                .insert(database)
                .await?;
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

async fn application_table_count(database: &DatabaseConnection) -> Result<usize, DbErr> {
    let manager = SchemaManager::new(database);
    let mut count = 0;
    for table in BASELINE_TABLES {
        if manager.has_table(table).await? {
            count += 1;
        }
    }
    Ok(count)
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
                    .shared_cache(false)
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
            SystemTime::now()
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
            BASELINE_TABLES.len()
        );
        assert_eq!(
            Migrator::get_applied_migrations(&database)
                .await
                .unwrap()
                .len(),
            5
        );
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn existing_schema_is_stamped_and_upgraded() {
        let path = temp_db();
        let database = connect(&path).await;
        database
            .execute_unprepared(include_str!("../baseline.sql"))
            .await
            .unwrap();
        run(&database).await.unwrap();
        run(&database).await.unwrap();
        assert_eq!(
            Migrator::get_applied_migrations(&database)
                .await
                .unwrap()
                .len(),
            5
        );
        let _ = std::fs::remove_file(&path);
    }
}
