pub mod entities;
mod migrate;

use sea_orm::{
    ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbBackend, DbErr, Statement,
};
use std::{path::Path, time::Duration};

/// Open `path`, applying v2 migrations when needed.
///
/// Missing files are created empty, then baselined. Existing databases that already
/// match the baseline are stamped without re-running `CREATE` statements.
pub async fn open_database(path: &Path) -> Result<DatabaseConnection, DbErr> {
    prepare_database_file(path)?;
    let absolute = path
        .canonicalize()
        .map_err(|error| DbErr::Custom(format!("DATABASE_URL file is not reachable: {error}")))?;
    let mut options = ConnectOptions::new("sqlite::memory:");
    options
        .max_connections(8)
        .min_connections(1)
        .connect_timeout(Duration::from_secs(5))
        .acquire_timeout(Duration::from_secs(5))
        .sqlx_logging(false)
        .map_sqlx_sqlite_opts(move |options| {
            options
                .filename(&absolute)
                .in_memory(false)
                // `ConnectOptions::new("sqlite::memory:")` enables shared cache, which uses
                // table-level locking and surfaces SQLITE_LOCKED (code 6) deadlocks under WAL.
                .shared_cache(false)
                .create_if_missing(true)
                .read_only(false)
                .foreign_keys(true)
                .busy_timeout(Duration::from_secs(5))
                .pragma("synchronous", "NORMAL")
                .pragma("temp_store", "MEMORY")
                .pragma("cache_size", "-16000")
        });
    let database = Database::connect(options).await?;
    let setup = async {
        enable_write_ahead_log(&database).await?;
        migrate::run(&database).await
    };
    if let Err(error) = setup.await {
        database.close().await?;
        return Err(error);
    }
    Ok(database)
}

/// Open a private, migrated in-memory SQLite database.
pub async fn open_in_memory_database() -> Result<DatabaseConnection, DbErr> {
    let mut options = ConnectOptions::new("sqlite::memory:");
    options
        .max_connections(1)
        .min_connections(1)
        .connect_timeout(Duration::from_secs(5))
        .acquire_timeout(Duration::from_secs(5))
        .sqlx_logging(false)
        .map_sqlx_sqlite_opts(|options| {
            options
                .in_memory(true)
                .shared_cache(false)
                .foreign_keys(true)
                .busy_timeout(Duration::from_secs(5))
        });
    let database = Database::connect(options).await?;
    if let Err(error) = migrate::run(&database).await {
        database.close().await?;
        return Err(error);
    }
    Ok(database)
}

async fn enable_write_ahead_log(database: &DatabaseConnection) -> Result<(), DbErr> {
    let mode = database
        .query_one_raw(Statement::from_string(
            DbBackend::Sqlite,
            "PRAGMA journal_mode = WAL",
        ))
        .await?
        .ok_or_else(|| DbErr::Custom("PRAGMA journal_mode returned no row".into()))?
        .try_get_by_index::<String>(0)?;
    if mode == "wal" {
        Ok(())
    } else {
        Err(DbErr::Custom(format!(
            "SQLite journal_mode is {mode}, expected wal"
        )))
    }
}

fn prepare_database_file(path: &Path) -> Result<(), DbErr> {
    if path.is_file() {
        return Ok(());
    }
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
    std::fs::File::create(path)
        .map_err(|error| DbErr::Custom(format!("Failed to create DATABASE_URL file: {error}")))?;
    Ok(())
}
