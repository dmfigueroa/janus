pub mod entities;
mod migrate;

use sea_orm::{ConnectOptions, Database, DatabaseConnection, DbErr};
use std::{path::Path, time::Duration};

pub use entities::{Watchlist, WatchlistItem};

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
        .max_connections(2)
        .min_connections(1)
        .connect_timeout(Duration::from_secs(5))
        .acquire_timeout(Duration::from_secs(5))
        .sqlx_logging(false)
        .map_sqlx_sqlite_opts(move |options| {
            options
                .filename(&absolute)
                .in_memory(false)
                .create_if_missing(true)
                .read_only(false)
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
