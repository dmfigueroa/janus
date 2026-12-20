use sea_orm::{
    ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbBackend, Statement, Value,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

static NEXT_TEMP_DB: AtomicUsize = AtomicUsize::new(0);

pub async fn empty_memory_db() -> DatabaseConnection {
    janus_v2::open_in_memory_database()
        .await
        .expect("open in-memory database")
}

pub async fn seeded_memory_db() -> DatabaseConnection {
    let database = empty_memory_db().await;
    seed_baseline(&database).await;
    database
}

pub async fn seed_baseline(database: &DatabaseConnection) {
    execute(
        database,
        "INSERT INTO watchlists(id, name, description, item_order_mode, created_at, updated_at) \
         VALUES(41, ?, ?, 'custom', '2020-01-01 12:30:00', '2020-01-01T12:30:00.000Z')",
        vec![
            "Café 東京 <collection>".into(),
            "Existing collection".into(),
        ],
    )
    .await;
    execute(
        database,
        "INSERT INTO watchlists(id, name) VALUES(42, 'ΟΣ')",
        vec![],
    )
    .await;
    let insert_item = "INSERT INTO watchlist_items(\
        id, watchlist_id, tmdb_id, source, media_type, title, parent_id, parent_title, \
        episode, custom_rank, is_watched, authors, release_date, poster_path\
    ) VALUES(?, 41, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)";
    execute(
        database,
        insert_item,
        vec![
            101_i64.into(),
            "ep-1".into(),
            "tmdb".into(),
            "episode".into(),
            "Opening <script>".into(),
            "show-1".into(),
            "A Show".into(),
            "1".into(),
            2_i64.into(),
            0_i64.into(),
            r#"["Écrivain","著者"]"#.into(),
            "2020-01-02".into(),
            Value::String(None),
        ],
    )
    .await;
    execute(
        database,
        insert_item,
        vec![
            102_i64.into(),
            "ep-2".into(),
            "tmdb".into(),
            "episode".into(),
            "Second".into(),
            "show-1".into(),
            "A Show".into(),
            "2".into(),
            1_i64.into(),
            1_i64.into(),
            Value::String(None),
            "2020-02-02".into(),
            "/poster.jpg".into(),
        ],
    )
    .await;
    execute(
        database,
        insert_item,
        vec![
            103_i64.into(),
            "book-1".into(),
            "google_books".into(),
            "book".into(),
            "Last".into(),
            Value::String(None),
            Value::String(None),
            Value::String(None),
            Value::BigInt(None),
            0_i64.into(),
            "[]".into(),
            Value::String(None),
            "https://images.example/poster.jpg".into(),
        ],
    )
    .await;
}

pub async fn set_release_mode(database: &DatabaseConnection, watchlist_id: i64, clear_ranks: bool) {
    execute(
        database,
        "UPDATE watchlists SET item_order_mode = 'release' WHERE id = ?",
        vec![watchlist_id.into()],
    )
    .await;
    if clear_ranks {
        execute(
            database,
            "UPDATE watchlist_items SET custom_rank = NULL WHERE watchlist_id = ?",
            vec![watchlist_id.into()],
        )
        .await;
    }
}

pub async fn seed_gapped_watchlist(database: &DatabaseConnection) {
    execute(
        database,
        "INSERT INTO watchlists(id, name, item_order_mode) VALUES(43, 'Gapped', 'custom')",
        vec![],
    )
    .await;
    for (id, tmdb_id, title, rank, release_date) in [
        (201_i64, "g-1", "First", 1_i64, "2020-01-01"),
        (202_i64, "g-2", "Second", 10_i64, "2020-02-01"),
        (203_i64, "g-3", "Third", 11_i64, "2020-03-01"),
        (204_i64, "g-4", "Fourth", 12_i64, "2020-04-01"),
    ] {
        execute(
            database,
            "INSERT INTO watchlist_items(\
                id, watchlist_id, tmdb_id, source, media_type, title, custom_rank, release_date\
            ) VALUES(?, 43, ?, 'tmdb', 'movie', ?, ?, ?)",
            vec![
                id.into(),
                tmdb_id.into(),
                title.into(),
                rank.into(),
                release_date.into(),
            ],
        )
        .await;
    }
}

pub async fn seed_release_tie_breaks(database: &DatabaseConnection) {
    set_release_mode(database, 41, true).await;
    let insert_item = "INSERT INTO watchlist_items(\
        id, watchlist_id, tmdb_id, source, media_type, title, parent_id, parent_title, \
        episode, custom_rank, is_watched, authors, release_date, poster_path\
    ) VALUES(?, 41, ?, 'tmdb', ?, ?, ?, ?, ?, NULL, ?, NULL, ?, NULL)";
    execute(
        database,
        insert_item,
        vec![
            104_i64.into(),
            "ep-3".into(),
            "episode".into(),
            "Same Day Tie".into(),
            "show-1".into(),
            "A Show".into(),
            "3".into(),
            0_i64.into(),
            "2020-01-02".into(),
        ],
    )
    .await;
    execute(
        database,
        insert_item,
        vec![
            105_i64.into(),
            "movie-empty-date".into(),
            "movie".into(),
            "Empty Date".into(),
            Value::String(None),
            Value::String(None),
            Value::String(None),
            0_i64.into(),
            "".into(),
        ],
    )
    .await;
    execute(
        database,
        insert_item,
        vec![
            106_i64.into(),
            "ep-4".into(),
            "episode".into(),
            "Next Year Watched".into(),
            "show-1".into(),
            "A Show".into(),
            "4".into(),
            1_i64.into(),
            "2021-03-03".into(),
        ],
    )
    .await;
}

pub async fn seed_unranked_in_release(database: &DatabaseConnection) {
    execute(
        database,
        "INSERT INTO watchlist_items(\
            id, watchlist_id, tmdb_id, source, media_type, title, custom_rank, is_watched, release_date\
        ) VALUES(107, 41, 'movie-unranked', 'tmdb', 'movie', 'Added In Release', NULL, 0, '2019-01-01')",
        vec![],
    )
    .await;
}

pub async fn seed_many_watchlists(database: &DatabaseConnection, count: usize) {
    for index in 0..count {
        execute(
            database,
            "INSERT INTO watchlists(name) VALUES(?)",
            vec![format!("Bulk list {index:02}").into()],
        )
        .await;
    }
}

pub async fn seed_bulk_watchlists(database: &DatabaseConnection, count: usize) {
    const STATES: [(usize, usize); 3] = [(0, 0), (2, 1), (2, 2)];
    const MODES: [&str; 2] = ["release", "custom"];
    for index in 0..count {
        let mode = MODES[index % MODES.len()];
        let inserted = database
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Sqlite,
                "INSERT INTO watchlists(name, item_order_mode) VALUES(?, ?)",
                vec![format!("Bulk list {index:02}").into(), mode.into()],
            ))
            .await
            .expect("insert bulk watchlist");
        let watchlist_id = i64::try_from(inserted.last_insert_id()).expect("watchlist id");
        let (items, watched) = STATES[index % STATES.len()];
        for item_index in 0..items {
            let item_id = watchlist_id * 100 + i64::try_from(item_index).expect("item index");
            let rank = i64::try_from(item_index + 1).expect("rank");
            let is_watched = i64::from(item_index < watched);
            execute(
                database,
                "INSERT INTO watchlist_items(\
                    id, watchlist_id, tmdb_id, source, media_type, title, custom_rank, is_watched, release_date\
                ) VALUES(?, ?, ?, 'tmdb', 'movie', ?, ?, ?, ?)",
                vec![
                    item_id.into(),
                    watchlist_id.into(),
                    format!("bulk-{watchlist_id}-{item_index}").into(),
                    format!("Bulk item {item_index}").into(),
                    rank.into(),
                    is_watched.into(),
                    format!("2020-0{}-01", item_index + 1).into(),
                ],
            )
            .await;
        }
    }
}

pub async fn install_reject_rank_trigger(database: &DatabaseConnection) {
    database
        .execute_unprepared(
            "CREATE TRIGGER reject_rank BEFORE UPDATE OF custom_rank ON watchlist_items \
             WHEN NEW.id = 102 BEGIN SELECT RAISE(ABORT, 'test failure'); END",
        )
        .await
        .expect("create reject_rank trigger");
}

pub async fn install_reject_item_title_trigger(database: &DatabaseConnection) {
    database
        .execute_unprepared(
            "CREATE TRIGGER reject_item_title BEFORE UPDATE OF title ON watchlist_items \
             WHEN NEW.id = 101 BEGIN SELECT RAISE(ABORT, 'item edit trigger failure'); END",
        )
        .await
        .expect("create reject_item_title trigger");
}

pub async fn mark_all_watched(database: &DatabaseConnection, watchlist_id: i64) {
    execute(
        database,
        "UPDATE watchlist_items SET is_watched = 1 WHERE watchlist_id = ?",
        vec![watchlist_id.into()],
    )
    .await;
}

pub async fn set_rollback_journal(path: &Path) {
    let database = connect_single_file(path, Duration::from_secs(5)).await;
    let mode = database
        .query_one_raw(Statement::from_string(
            DbBackend::Sqlite,
            "PRAGMA journal_mode = DELETE".to_owned(),
        ))
        .await
        .expect("switch journal mode")
        .expect("journal mode row")
        .try_get_by_index::<String>(0)
        .expect("journal mode string");
    assert_eq!(mode, "delete");
    database.close().await.expect("close rollback-journal db");
}

async fn execute(database: &DatabaseConnection, sql: &str, values: Vec<Value>) {
    database
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            sql,
            values,
        ))
        .await
        .expect("fixture SQL statement");
}

async fn connect_single_file(path: &Path, busy_timeout: Duration) -> DatabaseConnection {
    let owned_path = path.to_path_buf();
    let mut options = ConnectOptions::new("sqlite::memory:");
    options
        .max_connections(1)
        .min_connections(1)
        .connect_timeout(Duration::from_secs(5))
        .acquire_timeout(Duration::from_secs(5))
        .sqlx_logging(false)
        .map_sqlx_sqlite_opts(move |sqlite| {
            sqlite
                .filename(&owned_path)
                .in_memory(false)
                .shared_cache(false)
                .create_if_missing(false)
                .read_only(false)
                .busy_timeout(busy_timeout)
        });
    Database::connect(options)
        .await
        .expect("connect file sqlite")
}

/// File-backed SQLite database for tests that specifically exercise filesystem
/// persistence, journal modes, cross-connection locks, or spawning `janus-v2`.
pub struct TempDb(pub PathBuf);

impl TempDb {
    pub fn empty() -> Self {
        Self(std::env::temp_dir().join(format!(
            "janus-v2-{}-{}.db",
            std::process::id(),
            NEXT_TEMP_DB.fetch_add(1, Ordering::Relaxed)
        )))
    }

    pub async fn seeded() -> Self {
        let fixture = Self::empty();
        let database = janus_v2::open_database(&fixture.0)
            .await
            .expect("open temp fixture database");
        seed_baseline(&database).await;
        database.close().await.expect("close seeded temp fixture");
        fixture
    }

    pub async fn open(&self) -> DatabaseConnection {
        janus_v2::open_database(&self.0)
            .await
            .expect("open temp database")
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        for suffix in ["", "-wal", "-shm", "-journal"] {
            remove_database_file(&self.0, suffix);
        }
    }
}

fn remove_database_file(path: &Path, suffix: &str) {
    let target = if suffix.is_empty() {
        path.to_path_buf()
    } else {
        let mut name = path.as_os_str().to_os_string();
        name.push(suffix);
        PathBuf::from(name)
    };
    match std::fs::remove_file(&target) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) if std::thread::panicking() => {
            eprintln!("failed to remove {}: {error}", target.display());
        }
        Err(error) => panic!("failed to remove {}: {error}", target.display()),
    }
}

/// Holds a SQLite transaction lock on a separate connection using a dedicated
/// thread so it can be acquired and released synchronously even from callbacks.
pub struct SqliteLock {
    release: Option<mpsc::Sender<()>>,
    worker: Option<JoinHandle<()>>,
}

impl SqliteLock {
    pub fn acquire(path: &Path, mode: &str) -> Self {
        let statement = match mode {
            "exclusive" => "BEGIN EXCLUSIVE",
            "immediate" => "BEGIN IMMEDIATE",
            other => panic!("unknown sqlite lock mode: {other}"),
        };
        let owned_path = path.to_path_buf();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("sqlite lock runtime");
            runtime.block_on(async {
                let database = connect_single_file(&owned_path, Duration::ZERO).await;
                database
                    .execute_unprepared(statement)
                    .await
                    .expect("acquire sqlite lock");
                let _ = ready_tx.send(());
                let _ = release_rx.recv();
                let _ = database.execute_unprepared("ROLLBACK").await;
                let _ = database.close().await;
            });
        });
        ready_rx.recv().expect("sqlite lock ready handshake");
        Self {
            release: Some(release_tx),
            worker: Some(worker),
        }
    }

    pub fn release(mut self) {
        self.finish();
    }

    fn finish(&mut self) {
        drop(self.release.take());
        if let Some(worker) = self.worker.take() {
            worker.join().expect("sqlite lock worker");
        }
    }
}

impl Drop for SqliteLock {
    fn drop(&mut self) {
        self.finish();
    }
}

/// Holds an uncommitted write on a separate connection until `commit` is called.
pub struct HeldWrite {
    commit: Option<mpsc::Sender<()>>,
    committed: Option<mpsc::Receiver<()>>,
    worker: Option<JoinHandle<()>>,
}

impl HeldWrite {
    pub fn watch_all(path: &Path) -> Self {
        let owned_path = path.to_path_buf();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (commit_tx, commit_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("held write runtime");
            runtime.block_on(async {
                let database = connect_single_file(&owned_path, Duration::ZERO).await;
                database
                    .execute_unprepared("BEGIN IMMEDIATE")
                    .await
                    .expect("begin held write");
                database
                    .execute_unprepared(
                        "UPDATE watchlist_items SET is_watched = 1 WHERE watchlist_id = 41",
                    )
                    .await
                    .expect("update in held write");
                let _ = ready_tx.send(());
                if commit_rx.recv().is_ok() {
                    database
                        .execute_unprepared("COMMIT")
                        .await
                        .expect("commit held write");
                    let _ = done_tx.send(());
                } else {
                    let _ = database.execute_unprepared("ROLLBACK").await;
                }
                let _ = database.close().await;
            });
        });
        ready_rx.recv().expect("held write ready handshake");
        Self {
            commit: Some(commit_tx),
            committed: Some(done_rx),
            worker: Some(worker),
        }
    }

    pub fn commit(mut self) {
        if let Some(commit) = self.commit.take() {
            commit.send(()).expect("signal held write commit");
        }
        if let Some(committed) = self.committed.take() {
            committed.recv().expect("held write committed");
        }
        if let Some(worker) = self.worker.take() {
            worker.join().expect("held write worker");
        }
    }
}

impl Drop for HeldWrite {
    fn drop(&mut self) {
        drop(self.commit.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
