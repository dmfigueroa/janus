pub mod entities;

use sea_orm::{
    ActiveModelTrait, ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbBackend, DbErr, Set, Statement,
};
use sea_orm_migration::{prelude::*, seaql_migrations};
use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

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

pub async fn open_database(path: &Path) -> Result<DatabaseConnection, DbErr> {
    if !path.is_file() {
        if path.exists() {
            return Err(DbErr::Custom("DATABASE_URL must be a file".into()));
        }
        if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .map_err(|error| DbErr::Custom(format!("Failed to create DATABASE_URL directory: {error}")))?;
        }
        std::fs::File::create(path)
            .map_err(|error| DbErr::Custom(format!("Failed to create DATABASE_URL file: {error}")))?;
    }
    let absolute =
        path.canonicalize().map_err(|error| DbErr::Custom(format!("DATABASE_URL file is not reachable: {error}")))?;
    connect(Some(absolute)).await
}

pub async fn open_in_memory_database() -> Result<DatabaseConnection, DbErr> {
    connect(None).await
}

async fn connect(path: Option<PathBuf>) -> Result<DatabaseConnection, DbErr> {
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
            let sqlite = sqlite.shared_cache(false).foreign_keys(true).busy_timeout(Duration::from_secs(5));
            match &path {
                Some(absolute) => sqlite
                    .filename(absolute)
                    .in_memory(false)
                    .create_if_missing(true)
                    .read_only(false)
                    .pragma("synchronous", "NORMAL")
                    .pragma("temp_store", "MEMORY")
                    .pragma("cache_size", "-64000")
                    .pragma("mmap_size", "268435456")
                    .pragma("wal_autocheckpoint", "4000"),
                None => sqlite.in_memory(true),
            }
        });
    let database = Database::connect(options).await?;
    let setup = async {
        if is_file {
            let mode = database
                .query_one_raw(Statement::from_string(DbBackend::Sqlite, "PRAGMA journal_mode = WAL"))
                .await?
                .ok_or_else(|| DbErr::Custom("PRAGMA journal_mode returned no row".into()))?
                .try_get_by_index::<String>(0)?;
            if mode != "wal" {
                return Err(DbErr::Custom(format!("SQLite journal_mode is {mode}, expected wal")));
            }
        }
        migrate(&database).await
    };
    if let Err(error) = setup.await {
        database.close().await?;
        return Err(error);
    }
    Ok(database)
}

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
            Box::new(Step::Sql(
                "m20261221_consumption_events",
                Some(true),
                &[
                    "CREATE TABLE IF NOT EXISTS consumption_events (\
                        id INTEGER NOT NULL PRIMARY KEY AUTOINCREMENT CHECK (id > 0), \
                        event_type TEXT NOT NULL CHECK (event_type IN ('item_watched', 'item_unwatched', 'watchlist_skipped', 'watchlist_skip_undone', 'watchlist_paused', 'watchlist_resumed', 'watchlist_completed', 'watchlist_uncompleted')), \
                        recorded_at TEXT NOT NULL CHECK (typeof(recorded_at) IN ('text')), \
                        occurred_at TEXT CHECK (typeof(occurred_at) IN ('text', 'null')), \
                        compensates_event_id INTEGER CHECK (compensates_event_id IS NULL OR compensates_event_id > 0), \
                        watchlist_id INTEGER NOT NULL CHECK (watchlist_id > 0), \
                        watchlist_name TEXT NOT NULL CHECK (typeof(watchlist_name) IN ('text')), \
                        item_id INTEGER CHECK (item_id IS NULL OR item_id > 0), \
                        canonical_work_key TEXT CHECK (typeof(canonical_work_key) IN ('text', 'null')), \
                        source TEXT CHECK (typeof(source) IN ('text', 'null')), \
                        external_id TEXT CHECK (typeof(external_id) IN ('text', 'null')), \
                        media_type TEXT CHECK (media_type IS NULL OR media_type IN ('movie', 'episode', 'game', 'book', 'comic', 'anime', 'manga')), \
                        title TEXT CHECK (typeof(title) IN ('text', 'null')), \
                        parent_id TEXT CHECK (typeof(parent_id) IN ('text', 'null')), \
                        parent_title TEXT CHECK (typeof(parent_title) IN ('text', 'null')), \
                        season INTEGER, \
                        episode TEXT CHECK (typeof(episode) IN ('text', 'null')), \
                        poster_path TEXT CHECK (typeof(poster_path) IN ('text', 'null')), \
                        release_date TEXT CHECK (typeof(release_date) IN ('text', 'null')), \
                        vote_average REAL, \
                        runtime INTEGER, \
                        authors TEXT CHECK (typeof(authors) IN ('text', 'null')), \
                        item_added_at TEXT CHECK (typeof(item_added_at) IN ('text', 'null')), \
                        watchlist_total_items INTEGER CHECK (watchlist_total_items IS NULL OR watchlist_total_items >= 0)\
                    )",
                    "CREATE INDEX IF NOT EXISTS idx_consumption_events_occurred ON consumption_events (occurred_at, id)",
                    "CREATE INDEX IF NOT EXISTS idx_consumption_events_watchlist ON consumption_events (watchlist_id, id)",
                    "CREATE INDEX IF NOT EXISTS idx_consumption_events_work ON consumption_events (canonical_work_key, id)",
                    "CREATE TABLE IF NOT EXISTS annual_wrapped_snapshots (\
                        year INTEGER NOT NULL PRIMARY KEY CHECK (year >= 1970 AND year <= 9999), \
                        timezone_offset_seconds INTEGER NOT NULL, \
                        last_event_id INTEGER NOT NULL CHECK (last_event_id >= 0), \
                        frozen_at TEXT NOT NULL CHECK (typeof(frozen_at) IN ('text')), \
                        payload_json TEXT NOT NULL CHECK (typeof(payload_json) IN ('text') AND json_valid(payload_json))\
                    )",
                ],
            )),
            Box::new(Step::Sql(
                "m20261222_backfill_consumption_events",
                Some(true),
                &[
                    "INSERT INTO consumption_events (\
                        event_type, recorded_at, occurred_at, watchlist_id, watchlist_name, item_id, \
                        canonical_work_key, source, external_id, media_type, title, parent_id, parent_title, \
                        season, episode, poster_path, release_date, vote_average, runtime, authors, item_added_at\
                    ) \
                    SELECT 'item_watched', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), \
                        CASE WHEN w.last_watched_at IS NOT NULL \
                            AND replace(w.last_watched_at, 'T', ' ') >= replace(wi.added_at, 'T', ' ') \
                            AND substr(w.last_watched_at, 1, 4) != substr(wi.added_at, 1, 4) \
                            THEN w.last_watched_at ELSE wi.added_at END, \
                        w.id, w.name, wi.id, \
                        CASE WHEN trim(wi.tmdb_id) != '' \
                            THEN lower(trim(wi.source)) || ':' || wi.media_type || ':' || trim(wi.tmdb_id) \
                            ELSE lower(trim(wi.source)) || ':' || wi.media_type || ':' || lower(trim(COALESCE(wi.parent_title, ''))) || ':' || lower(trim(wi.title)) END, \
                        wi.source, wi.tmdb_id, wi.media_type, wi.title, wi.parent_id, wi.parent_title, \
                        wi.season, wi.episode, wi.poster_path, wi.release_date, wi.vote_average, wi.runtime, wi.authors, wi.added_at \
                    FROM watchlist_items wi JOIN watchlists w ON w.id = wi.watchlist_id \
                    WHERE wi.is_watched = 1 AND NOT EXISTS (\
                        SELECT 1 FROM consumption_events ce WHERE ce.event_type = 'item_watched' \
                            AND ce.watchlist_id = wi.watchlist_id AND ce.item_id = wi.id \
                            AND ce.id NOT IN (SELECT compensates_event_id FROM consumption_events WHERE compensates_event_id IS NOT NULL)\
                    ) ORDER BY wi.added_at ASC, wi.id ASC",
                    "INSERT INTO consumption_events (\
                        event_type, recorded_at, occurred_at, watchlist_id, watchlist_name, watchlist_total_items\
                    ) \
                    SELECT 'watchlist_completed', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), \
                        CASE WHEN w.last_watched_at IS NOT NULL \
                            AND replace(w.last_watched_at, 'T', ' ') >= replace(MAX(wi.added_at), 'T', ' ') \
                            THEN w.last_watched_at ELSE MAX(wi.added_at) END, \
                        w.id, w.name, COUNT(wi.id) \
                    FROM watchlists w JOIN watchlist_items wi ON wi.watchlist_id = w.id \
                    WHERE NOT EXISTS (\
                        SELECT 1 FROM consumption_events ce WHERE ce.event_type = 'watchlist_completed' \
                            AND ce.watchlist_id = w.id \
                            AND ce.id NOT IN (SELECT compensates_event_id FROM consumption_events WHERE compensates_event_id IS NOT NULL)\
                    ) GROUP BY w.id, w.name, w.last_watched_at \
                    HAVING COUNT(wi.id) > 0 AND SUM(CASE WHEN wi.is_watched = 1 THEN 1 ELSE 0 END) = COUNT(wi.id)",
                    "INSERT INTO consumption_events (event_type, recorded_at, occurred_at, watchlist_id, watchlist_name) \
                    SELECT 'watchlist_paused', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), w.paused_at, w.id, w.name \
                    FROM watchlists w \
                    WHERE w.paused_at IS NOT NULL AND NOT EXISTS (\
                        SELECT 1 FROM consumption_events ce WHERE ce.event_type = 'watchlist_paused' AND ce.watchlist_id = w.id\
                    )",
                ],
            )),
            Box::new(Step::Sql(
                "m20261223_wrapped_performance",
                Some(true),
                &[
                    "CREATE INDEX IF NOT EXISTS idx_watchlist_items_added_at ON watchlist_items (added_at)",
                    "CREATE INDEX IF NOT EXISTS idx_watchlist_items_parent_watched ON watchlist_items (media_type, watchlist_id, is_watched, parent_id, parent_title) WHERE parent_title IS NOT NULL",
                    "CREATE INDEX IF NOT EXISTS idx_consumption_events_compensating ON consumption_events (event_type, compensates_event_id) WHERE event_type IN ('item_unwatched', 'watchlist_skip_undone', 'watchlist_uncompleted')",
                    "CREATE INDEX IF NOT EXISTS idx_consumption_events_type_occurred ON consumption_events (event_type, occurred_at, id)",
                ],
            )),
            Box::new(Step::Sql(
                "m20261224_scale_performance",
                Some(true),
                &[
                    "CREATE TABLE IF NOT EXISTS watchlist_stats (\
                        watchlist_id INTEGER NOT NULL PRIMARY KEY REFERENCES watchlists(id) ON DELETE CASCADE, \
                        total_items INTEGER NOT NULL DEFAULT 0, \
                        watched_items INTEGER NOT NULL DEFAULT 0, \
                        next_item_id INTEGER, \
                        next_media_type TEXT, \
                        cover_item_id INTEGER, \
                        next_dirty INTEGER NOT NULL DEFAULT 1\
                    )",
                    "CREATE INDEX IF NOT EXISTS idx_watchlist_stats_dirty ON watchlist_stats (watchlist_id) WHERE next_dirty = 1",
                    "CREATE INDEX IF NOT EXISTS idx_watchlist_stats_eligible ON watchlist_stats (watchlist_id, next_media_type) WHERE total_items > watched_items",
                    "CREATE INDEX IF NOT EXISTS idx_watchlists_recency ON watchlists (last_watched_at, created_at, id)",
                    "CREATE INDEX IF NOT EXISTS idx_watchlists_created_desc ON watchlists (created_at DESC, id DESC)",
                    "CREATE INDEX IF NOT EXISTS idx_consumption_events_occurred_desc ON consumption_events (occurred_at DESC, id DESC) WHERE occurred_at IS NOT NULL",
                    "CREATE INDEX IF NOT EXISTS idx_consumption_events_watched_occurred_desc ON consumption_events (occurred_at DESC, canonical_work_key DESC, id DESC) WHERE event_type = 'item_watched' AND occurred_at IS NOT NULL",
                    "CREATE INDEX IF NOT EXISTS idx_consumption_events_watched_media_occurred ON consumption_events (media_type, occurred_at DESC, id DESC) WHERE event_type = 'item_watched' AND occurred_at IS NOT NULL",
                    "CREATE INDEX IF NOT EXISTS idx_consumption_events_compensates ON consumption_events (compensates_event_id) WHERE compensates_event_id IS NOT NULL",
                    "CREATE INDEX IF NOT EXISTS idx_consumption_events_open_item ON consumption_events (watchlist_id, item_id, event_type, id DESC)",
                    "CREATE INDEX IF NOT EXISTS idx_watchlist_items_added_year_canonical ON watchlist_items (\
                        substr(added_at, 1, 4), \
                        (CASE WHEN trim(tmdb_id) != '' \
                            THEN lower(trim(source)) || ':' || media_type || ':' || trim(tmdb_id) \
                            ELSE lower(trim(source)) || ':' || media_type || ':' || lower(trim(COALESCE(parent_title, ''))) || ':' || lower(trim(title)) END)\
                    )",
                    "INSERT OR REPLACE INTO watchlist_stats (watchlist_id, total_items, watched_items, next_dirty) \
                     SELECT w.id, COALESCE(c.total_items, 0), COALESCE(c.watched_items, 0), CASE WHEN COALESCE(c.total_items, 0) > 0 THEN 1 ELSE 0 END \
                     FROM watchlists w \
                     LEFT JOIN (\
                         SELECT watchlist_id, COUNT(id) AS total_items, SUM(CASE WHEN is_watched != 0 THEN 1 ELSE 0 END) AS watched_items \
                         FROM watchlist_items GROUP BY watchlist_id\
                     ) c ON c.watchlist_id = w.id",
                    "CREATE TRIGGER IF NOT EXISTS watchlist_stats_watchlists_insert AFTER INSERT ON watchlists BEGIN \
                        INSERT OR IGNORE INTO watchlist_stats (watchlist_id, total_items, watched_items, next_dirty) VALUES (NEW.id, 0, 0, 0); \
                     END",
                    "CREATE TRIGGER IF NOT EXISTS watchlist_stats_watchlists_mode AFTER UPDATE OF item_order_mode ON watchlists \
                     WHEN OLD.item_order_mode != NEW.item_order_mode BEGIN \
                        UPDATE watchlist_stats SET next_dirty = 1 WHERE watchlist_id = NEW.id; \
                     END",
                    "CREATE TRIGGER IF NOT EXISTS watchlist_stats_items_insert AFTER INSERT ON watchlist_items BEGIN \
                        INSERT INTO watchlist_stats (watchlist_id, total_items, watched_items, next_dirty) \
                        VALUES (NEW.watchlist_id, 1, CASE WHEN NEW.is_watched != 0 THEN 1 ELSE 0 END, 1) \
                        ON CONFLICT(watchlist_id) DO UPDATE SET \
                            total_items = total_items + 1, \
                            watched_items = watched_items + CASE WHEN NEW.is_watched != 0 THEN 1 ELSE 0 END, \
                            next_dirty = 1; \
                     END",
                    "CREATE TRIGGER IF NOT EXISTS watchlist_stats_items_delete AFTER DELETE ON watchlist_items BEGIN \
                        UPDATE watchlist_stats \
                        SET total_items = MAX(0, total_items - 1), \
                            watched_items = MAX(0, watched_items - CASE WHEN OLD.is_watched != 0 THEN 1 ELSE 0 END), \
                            next_dirty = 1 \
                        WHERE watchlist_id = OLD.watchlist_id; \
                     END",
                    "CREATE TRIGGER IF NOT EXISTS watchlist_stats_items_update_same \
                     AFTER UPDATE OF is_watched, release_date, custom_rank, media_type, poster_path ON watchlist_items \
                     WHEN OLD.watchlist_id = NEW.watchlist_id BEGIN \
                        UPDATE watchlist_stats \
                        SET watched_items = MAX(0, watched_items + (CASE WHEN NEW.is_watched != 0 THEN 1 ELSE 0 END) - (CASE WHEN OLD.is_watched != 0 THEN 1 ELSE 0 END)), \
                            next_dirty = 1 \
                        WHERE watchlist_id = NEW.watchlist_id; \
                     END",
                    "CREATE TRIGGER IF NOT EXISTS watchlist_stats_items_update_move \
                     AFTER UPDATE OF watchlist_id ON watchlist_items \
                     WHEN OLD.watchlist_id != NEW.watchlist_id BEGIN \
                        UPDATE watchlist_stats \
                        SET total_items = MAX(0, total_items - 1), \
                            watched_items = MAX(0, watched_items - CASE WHEN OLD.is_watched != 0 THEN 1 ELSE 0 END), \
                            next_dirty = 1 \
                        WHERE watchlist_id = OLD.watchlist_id; \
                        INSERT INTO watchlist_stats (watchlist_id, total_items, watched_items, next_dirty) \
                        VALUES (NEW.watchlist_id, 1, CASE WHEN NEW.is_watched != 0 THEN 1 ELSE 0 END, 1) \
                        ON CONFLICT(watchlist_id) DO UPDATE SET \
                            total_items = total_items + 1, \
                            watched_items = watched_items + CASE WHEN NEW.is_watched != 0 THEN 1 ELSE 0 END, \
                            next_dirty = 1; \
                     END",
                    "CREATE VIRTUAL TABLE IF NOT EXISTS watchlist_items_fts USING fts5(\
                        title, parent_title, episode, \
                        tokenize='trigram'\
                    )",
                    "INSERT OR REPLACE INTO watchlist_items_fts(rowid, title, parent_title, episode) \
                     SELECT id, title, parent_title, episode FROM watchlist_items",
                    "CREATE TRIGGER IF NOT EXISTS watchlist_items_fts_insert AFTER INSERT ON watchlist_items BEGIN \
                        INSERT OR REPLACE INTO watchlist_items_fts(rowid, title, parent_title, episode) VALUES (NEW.id, NEW.title, NEW.parent_title, NEW.episode); \
                     END",
                    "CREATE TRIGGER IF NOT EXISTS watchlist_items_fts_delete AFTER DELETE ON watchlist_items BEGIN \
                        DELETE FROM watchlist_items_fts WHERE rowid = OLD.id; \
                     END",
                    "CREATE TRIGGER IF NOT EXISTS watchlist_items_fts_update AFTER UPDATE OF title, parent_title, episode ON watchlist_items BEGIN \
                        DELETE FROM watchlist_items_fts WHERE rowid = OLD.id; \
                        INSERT OR REPLACE INTO watchlist_items_fts(rowid, title, parent_title, episode) VALUES (NEW.id, NEW.title, NEW.parent_title, NEW.episode); \
                     END",
                    "CREATE TRIGGER IF NOT EXISTS watchlist_items_fts_wl_delete BEFORE DELETE ON watchlists BEGIN \
                        DELETE FROM watchlist_items_fts WHERE rowid IN (SELECT id FROM watchlist_items WHERE watchlist_id = OLD.id); \
                     END",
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

async fn migrate(database: &DatabaseConnection) -> Result<(), DbErr> {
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

    async fn raw_connect(path: &Path) -> DatabaseConnection {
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
        let database = raw_connect(&path).await;
        migrate(&database).await.unwrap();
        assert_eq!(application_table_count(&database).await.unwrap(), TABLES.len());
        assert_eq!(Migrator::get_applied_migrations(&database).await.unwrap().len(), 9);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn existing_schema_is_stamped_and_upgraded() {
        let path = temp_db();
        let database = raw_connect(&path).await;
        database.execute_unprepared(include_str!("baseline.sql")).await.unwrap();
        migrate(&database).await.unwrap();
        migrate(&database).await.unwrap();
        assert_eq!(Migrator::get_applied_migrations(&database).await.unwrap().len(), 9);
        let _ = std::fs::remove_file(&path);
    }
}
