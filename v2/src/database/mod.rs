mod entities;
mod migrate;

use sea_orm::{ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbErr};
use std::{path::Path, time::Duration};

pub use entities::{Lineup, LineupWatchlist, Watchlist, WatchlistItem};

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
    migrate::run(&database).await?;
    validate_values(&database).await?;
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

async fn validate_values(database: &DatabaseConnection) -> Result<(), DbErr> {
    let checks = [
        "SELECT count(*) AS invalid FROM watchlists WHERE id <= 0 OR typeof(name) != 'text' OR item_order_mode NOT IN ('release','custom') OR typeof(created_at) != 'text' OR typeof(updated_at) NOT IN ('text','null') OR typeof(last_watched_at) NOT IN ('text','null') OR typeof(last_item_added_at) NOT IN ('text','null') OR typeof(paused_at) NOT IN ('text','null')",
        "SELECT count(*) AS invalid FROM watchlist_items WHERE id <= 0 OR typeof(tmdb_id) != 'text' OR typeof(source) != 'text' OR typeof(title) != 'text' OR media_type NOT IN ('movie','episode','game','book','comic','anime','manga') OR typeof(is_watched) != 'integer' OR is_watched NOT IN (0,1) OR typeof(added_at) != 'text' OR (authors IS NOT NULL AND CASE WHEN json_valid(authors) THEN json_type(authors) != 'array' OR EXISTS (SELECT 1 FROM json_each(authors) WHERE type != 'text') ELSE 1 END)",
        "SELECT count(*) AS invalid FROM lineups WHERE id <= 0 OR typeof(kind) != 'text' OR kind NOT IN ('system','custom') OR (kind = 'system' AND (system_key IS NULL OR typeof(system_key) != 'text' OR system_key NOT IN ('movie','television','game','book','comic'))) OR (kind = 'custom' AND system_key IS NOT NULL) OR typeof(name) != 'text' OR typeof(enabled) != 'integer' OR enabled NOT IN (0,1) OR typeof(rank) != 'integer'",
    ];
    for sql in checks {
        let row = database
            .query_one_raw(sea_orm::Statement::from_string(
                sea_orm::DbBackend::Sqlite,
                sql.to_owned(),
            ))
            .await?
            .ok_or_else(|| DbErr::Custom("Invalid stored database values".into()))?;
        if row.try_get::<i64>("", "invalid")? != 0 {
            return Err(DbErr::Custom("Invalid stored database values".into()));
        }
    }
    let foreign_key_violations = database
        .query_all_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Sqlite,
            "PRAGMA foreign_key_check".to_owned(),
        ))
        .await?;
    if !foreign_key_violations.is_empty() {
        return Err(DbErr::Custom("Invalid stored database values".into()));
    }
    Ok(())
}
