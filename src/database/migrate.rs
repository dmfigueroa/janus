use sea_orm::{ActiveModelTrait, DatabaseConnection, DbErr, Set};
use sea_orm_migration::{prelude::*, seaql_migrations};
use std::time::{SystemTime, UNIX_EPOCH};

const BASELINE_NAME: &str = "m20251205_baseline";
const TABLES: [(&str, &str); 4] = [
    (
        "watchlists",
        "id, name, description, created_at, item_order_mode, updated_at, last_watched_at, last_item_added_at, paused_at",
    ),
    ("lineups", "id, kind, system_key, name, enabled, rank"),
    (
        "watchlist_items",
        "id, watchlist_id, tmdb_id, source, media_type, title, is_watched, authors, added_at, vote_average, parent_id, parent_title, episode, poster_path, release_date, season, runtime, custom_rank",
    ),
    ("lineup_watchlists", "lineup_id, watchlist_id"),
];

const CONSTRAINED_DDL: &str = "\
CREATE TABLE constrained_watchlists (id INTEGER NOT NULL PRIMARY KEY AUTOINCREMENT CHECK (id > 0), name TEXT NOT NULL CHECK (typeof(name) IN ('text')), description TEXT, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP CHECK (typeof(created_at) IN ('text')), item_order_mode TEXT NOT NULL DEFAULT 'release' CHECK (item_order_mode IN ('release', 'custom')), updated_at TEXT CHECK (typeof(updated_at) IN ('text', 'null')), last_watched_at TEXT CHECK (typeof(last_watched_at) IN ('text', 'null')), last_item_added_at TEXT CHECK (typeof(last_item_added_at) IN ('text', 'null')), paused_at TEXT CHECK (typeof(paused_at) IN ('text', 'null')));
CREATE TABLE constrained_lineups (id INTEGER NOT NULL PRIMARY KEY AUTOINCREMENT CHECK (id > 0), kind TEXT NOT NULL CHECK (typeof(kind) IN ('text')), system_key TEXT, name TEXT NOT NULL CHECK (typeof(name) IN ('text')), enabled INTEGER NOT NULL DEFAULT 1 CHECK (typeof(enabled) IN ('integer') AND enabled IN (0, 1)), rank INTEGER NOT NULL CHECK (typeof(rank) IN ('integer')), CHECK ((kind = 'custom' AND system_key IS NULL) OR (kind = 'system' AND typeof(system_key) IN ('text') AND system_key IN ('movie', 'television', 'game', 'book', 'comic'))));
CREATE TABLE constrained_watchlist_items (id INTEGER NOT NULL PRIMARY KEY AUTOINCREMENT CHECK (id > 0), watchlist_id INTEGER NOT NULL REFERENCES constrained_watchlists(id) ON DELETE CASCADE, tmdb_id TEXT NOT NULL CHECK (typeof(tmdb_id) IN ('text')), source TEXT NOT NULL DEFAULT 'tmdb' CHECK (typeof(source) IN ('text')), media_type TEXT NOT NULL CHECK (media_type IN ('movie', 'episode', 'game', 'book', 'comic', 'anime', 'manga')), title TEXT NOT NULL CHECK (typeof(title) IN ('text')), is_watched INTEGER NOT NULL DEFAULT 0 CHECK (typeof(is_watched) IN ('integer') AND is_watched IN (0, 1)), authors TEXT, added_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP CHECK (typeof(added_at) IN ('text')), vote_average REAL, parent_id TEXT, parent_title TEXT, episode TEXT, poster_path TEXT, release_date TEXT, season INTEGER, runtime INTEGER, custom_rank INTEGER);
CREATE TABLE constrained_lineup_watchlists (lineup_id INTEGER NOT NULL REFERENCES constrained_lineups(id) ON DELETE CASCADE, watchlist_id INTEGER NOT NULL REFERENCES constrained_watchlists(id) ON DELETE CASCADE);
CREATE TRIGGER authors_strings_INSERT BEFORE INSERT ON constrained_watchlist_items WHEN NEW.authors IS NOT NULL AND CASE WHEN json_valid(NEW.authors) THEN json_type(NEW.authors) != 'array' OR EXISTS (SELECT 1 FROM json_each(NEW.authors) WHERE type != 'text') ELSE 1 END BEGIN SELECT RAISE(ABORT, 'authors must be a JSON array of strings'); END;
CREATE TRIGGER authors_strings_UPDATE BEFORE UPDATE ON constrained_watchlist_items WHEN NEW.authors IS NOT NULL AND CASE WHEN json_valid(NEW.authors) THEN json_type(NEW.authors) != 'array' OR EXISTS (SELECT 1 FROM json_each(NEW.authors) WHERE type != 'text') ELSE 1 END BEGIN SELECT RAISE(ABORT, 'authors must be a JSON array of strings'); END;";

const CONSTRAINED_INDEXES: &str = "\
CREATE UNIQUE INDEX unique_watchlist_item ON watchlist_items (watchlist_id, tmdb_id, media_type);
CREATE INDEX by_watchlist_release_date ON watchlist_items (watchlist_id, release_date);
CREATE INDEX by_watchlist_custom_rank ON watchlist_items (watchlist_id, custom_rank);
CREATE UNIQUE INDEX lineups_system_key_unique ON lineups (system_key);
CREATE UNIQUE INDEX unique_lineup_watchlist ON lineup_watchlists (lineup_id, watchlist_id);";

struct Migrator;
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(Step::Sql(BASELINE_NAME, None, &[include_str!("baseline.sql")])),
            Box::new(Step::Constraints),
            Box::new(Step::Sql(
                "m20261214_rotation_entry_position",
                Some(true),
                &[
                    "ALTER TABLE watchlists ADD COLUMN rotation_entry_position TEXT CHECK (typeof(rotation_entry_position) IN ('text', 'null'))",
                ],
            )),
            Box::new(Step::Sql(
                "m20261216_watchlist_revisions",
                Some(true),
                &[
                    "CREATE TABLE IF NOT EXISTS watchlist_revisions (watchlist_id INTEGER NOT NULL PRIMARY KEY REFERENCES watchlists(id) ON DELETE CASCADE, revision INTEGER NOT NULL DEFAULT 0)",
                ],
            )),
            Box::new(Step::Sql(
                "m20261219_performance_indexes",
                Some(true),
                &[
                    "CREATE INDEX IF NOT EXISTS idx_watchlist_items_release_order ON watchlist_items (watchlist_id, (CASE WHEN release_date IS NULL OR release_date = '' THEN 1 ELSE 0 END), release_date, id)",
                    "CREATE INDEX IF NOT EXISTS idx_watchlist_items_custom_order ON watchlist_items (watchlist_id, (custom_rank IS NULL), custom_rank, (CASE WHEN release_date IS NULL OR release_date = '' THEN 1 ELSE 0 END), release_date, id)",
                    "CREATE INDEX IF NOT EXISTS idx_watchlist_items_watched_release ON watchlist_items (watchlist_id, is_watched, (CASE WHEN release_date IS NULL OR release_date = '' THEN 1 ELSE 0 END), release_date, id, media_type)",
                    "CREATE INDEX IF NOT EXISTS idx_watchlist_items_watched_custom ON watchlist_items (watchlist_id, is_watched, (custom_rank IS NULL), custom_rank, (CASE WHEN release_date IS NULL OR release_date = '' THEN 1 ELSE 0 END), release_date, id, media_type)",
                    "CREATE INDEX IF NOT EXISTS idx_watchlist_items_parent ON watchlist_items (watchlist_id, parent_id, media_type, source, tmdb_id)",
                    "CREATE INDEX IF NOT EXISTS idx_lineup_watchlists_watchlist ON lineup_watchlists (watchlist_id)",
                ],
            )),
        ]
    }
}

enum Step {
    Sql(&'static str, Option<bool>, &'static [&'static str]),
    Constraints,
}
impl MigrationName for Step {
    fn name(&self) -> &str {
        match self {
            Self::Sql(name, ..) => name,
            Self::Constraints => "m20261210_constraints",
        }
    }
}
#[async_trait::async_trait]
impl MigrationTrait for Step {
    fn use_transaction(&self) -> Option<bool> {
        match self {
            Self::Sql(_, transaction, _) => *transaction,
            Self::Constraints => Some(true),
        }
    }
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        match self {
            Self::Sql(_, _, statements) => {
                for sql in *statements {
                    manager.get_connection().execute_unprepared(sql).await?;
                }
                Ok(())
            }
            Self::Constraints => rebuild_constrained_tables(manager).await.map_err(|error| {
                DbErr::Custom(format!("Invalid stored database values or constraint migration failure: {error}"))
            }),
        }
    }
}

pub async fn run(database: &DatabaseConnection) -> Result<(), DbErr> {
    Migrator::install(database).await?;
    if Migrator::get_pending_migrations(database).await?.is_empty() {
        return Ok(());
    }
    if Migrator::get_applied_migrations(database).await?.is_empty() {
        match application_table_count(database).await? {
            0 => {}
            count if count == TABLES.len() => {
                let applied_at = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_err(|error| DbErr::Custom(error.to_string()))?
                    .as_secs() as i64;
                seaql_migrations::ActiveModel { version: Set(BASELINE_NAME.to_owned()), applied_at: Set(applied_at) }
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
    for (table, _) in TABLES {
        if manager.has_table(table).await? {
            count += 1;
        }
    }
    Ok(count)
}

async fn rebuild_constrained_tables(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    let connection = manager.get_connection();
    let sequences = connection
        .query_all(
            &Query::select()
                .columns([Alias::new("name"), Alias::new("seq")])
                .from(Alias::new("sqlite_sequence"))
                .to_owned(),
        )
        .await?;
    connection.execute_unprepared(CONSTRAINED_DDL).await?;
    for (table, cols) in TABLES {
        connection
            .execute_unprepared(&format!("INSERT INTO constrained_{table} ({cols}) SELECT {cols} FROM {table}"))
            .await?;
    }
    for (table, _) in TABLES.into_iter().rev() {
        connection.execute_unprepared(&format!("DROP TABLE {table}")).await?;
    }
    for (table, _) in TABLES {
        connection.execute_unprepared(&format!("ALTER TABLE constrained_{table} RENAME TO {table}")).await?;
    }
    for sequence in sequences {
        let (name, value): (String, i64) = (sequence.try_get("", "name")?, sequence.try_get("", "seq")?);
        if TABLES.iter().any(|(table, _)| *table == name) {
            connection
                .execute(
                    &Query::update()
                        .table(Alias::new("sqlite_sequence"))
                        .value(Alias::new("seq"), value)
                        .and_where(Expr::col(Alias::new("name")).eq(name))
                        .to_owned(),
                )
                .await?;
        }
    }
    connection.execute_unprepared(CONSTRAINED_INDEXES).await?;
    Ok(())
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
            .map_sqlx_sqlite_opts(move |s| {
                s.filename(&path)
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
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ))
    }
    #[tokio::test]
    async fn empty_database_applies_baseline() {
        let path = temp_db();
        let database = connect(&path).await;
        run(&database).await.unwrap();
        assert_eq!(application_table_count(&database).await.unwrap(), TABLES.len());
        assert_eq!(Migrator::get_applied_migrations(&database).await.unwrap().len(), 5);
        let _ = std::fs::remove_file(&path);
    }
    #[tokio::test]
    async fn existing_schema_is_stamped_and_upgraded() {
        let path = temp_db();
        let database = connect(&path).await;
        database.execute_unprepared(include_str!("baseline.sql")).await.unwrap();
        run(&database).await.unwrap();
        run(&database).await.unwrap();
        assert_eq!(Migrator::get_applied_migrations(&database).await.unwrap().len(), 5);
        let _ = std::fs::remove_file(&path);
    }
}
