pub mod entities;
mod migrate;

use sea_orm::{
    ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbBackend, DbErr, Statement,
};
use std::{path::Path, time::Duration};

pub async fn open_database(path: &Path) -> Result<DatabaseConnection, DbErr> {
    if !path.is_file() {
        if path.exists() {
            return Err(DbErr::Custom("DATABASE_URL must be a file".into()));
        }
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|error| {
                DbErr::Custom(format!("Failed to create DATABASE_URL directory: {error}"))
            })?;
        }
        std::fs::File::create(path).map_err(|error| {
            DbErr::Custom(format!("Failed to create DATABASE_URL file: {error}"))
        })?;
    }
    let absolute = path
        .canonicalize()
        .map_err(|error| DbErr::Custom(format!("DATABASE_URL file is not reachable: {error}")))?;
    connect(Some(absolute)).await
}

pub async fn open_in_memory_database() -> Result<DatabaseConnection, DbErr> {
    connect(None).await
}

async fn connect(path: Option<std::path::PathBuf>) -> Result<DatabaseConnection, DbErr> {
    let is_file = path.is_some();
    let mut options = ConnectOptions::new("sqlite::memory:");
    options
        .max_connections(if is_file { 8 } else { 1 })
        .min_connections(1)
        .connect_timeout(Duration::from_secs(5))
        .acquire_timeout(Duration::from_secs(5))
        .sqlx_logging(false)
        .map_sqlx_sqlite_opts(move |sqlite| {
            // Avoid shared cache: table-level locking causes SQLITE_LOCKED under WAL.
            let sqlite = sqlite
                .shared_cache(false)
                .foreign_keys(true)
                .busy_timeout(Duration::from_secs(5));
            match &path {
                Some(absolute) => sqlite
                    .filename(absolute)
                    .in_memory(false)
                    .create_if_missing(true)
                    .read_only(false)
                    .pragma("synchronous", "NORMAL")
                    .pragma("temp_store", "MEMORY")
                    .pragma("cache_size", "-16000"),
                None => sqlite.in_memory(true),
            }
        });
    let database = Database::connect(options).await?;
    let setup = async {
        if is_file {
            let mode = database
                .query_one_raw(Statement::from_string(
                    DbBackend::Sqlite,
                    "PRAGMA journal_mode = WAL",
                ))
                .await?
                .ok_or_else(|| DbErr::Custom("PRAGMA journal_mode returned no row".into()))?
                .try_get_by_index::<String>(0)?;
            if mode != "wal" {
                return Err(DbErr::Custom(format!(
                    "SQLite journal_mode is {mode}, expected wal"
                )));
            }
        }
        migrate::run(&database).await
    };
    if let Err(error) = setup.await {
        database.close().await?;
        return Err(error);
    }
    Ok(database)
}
