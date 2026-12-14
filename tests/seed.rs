use janus_v2::{
    Authors, ItemOrderMode, Lineup, MediaType, SeedOutcome, SystemLineupKey, Watchlists,
    addition::{MediaAddition, WatchlistWriteResult, add_provider_media},
    dialog::NewWatchlist,
    integrations::{
        Providers,
        tmdb::{FixtureTransport, TmdbClient},
    },
    open_database, read_lineups, seed_preview,
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

static NEXT_DATABASE_ID: AtomicUsize = AtomicUsize::new(0);

struct TempDatabase(PathBuf);

impl TempDatabase {
    fn fresh(label: &str) -> Self {
        Self(std::env::temp_dir().join(format!(
            "janus-v2-seed-{label}-{}-{}.db",
            std::process::id(),
            NEXT_DATABASE_ID.fetch_add(1, Ordering::Relaxed)
        )))
    }
}

impl Drop for TempDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        for suffix in ["-wal", "-shm"] {
            let mut sidecar = self.0.as_os_str().to_os_string();
            sidecar.push(suffix);
            let _ = std::fs::remove_file(sidecar);
        }
    }
}

#[tokio::test]
async fn seed_preview_populates_empty_database_with_demo_watchlists_and_items() {
    let temp = TempDatabase::fresh("populate");
    let database = open_database(&temp.0).await.expect("open database");

    let outcome = seed_preview(&database).await.expect("seed preview");
    let SeedOutcome::Seeded(seeded) = outcome else {
        panic!("expected SeedOutcome::Seeded, got {outcome:?}");
    };
    let seeded_summary: Vec<(&str, usize)> = seeded
        .iter()
        .map(|entry| (entry.name, entry.item_count))
        .collect();
    assert_eq!(
        seeded_summary,
        vec![
            ("Marvel Cinematic Universe", 9),
            ("Star Wars", 7),
            ("Anime & Manga", 7),
            ("Reading List", 4),
        ]
    );

    let lists = Watchlists(database);

    let mcu = lists
        .detail(seeded[0].id)
        .await
        .expect("read MCU")
        .expect("MCU exists");
    assert_eq!(
        mcu.watchlist.watchlist.item_order_mode,
        ItemOrderMode::Release
    );
    assert_eq!(mcu.watchlist.stats.total_items, 9);
    assert_eq!(mcu.watchlist.stats.watched_items, 6);
    assert!(mcu.items.iter().all(|item| {
        item.media_type == MediaType::Movie
            && item.source == "tmdb"
            && item.custom_rank.is_none()
            && item.authors.is_none()
            && item.poster_path.is_none()
    }));

    let star_wars = lists
        .detail(seeded[1].id)
        .await
        .expect("read Star Wars")
        .expect("Star Wars exists");
    assert_eq!(
        star_wars.watchlist.watchlist.item_order_mode,
        ItemOrderMode::Release
    );
    assert_eq!(star_wars.watchlist.stats.total_items, 7);
    assert_eq!(star_wars.watchlist.stats.watched_items, 3);
    assert!(star_wars.items.iter().all(|item| {
        item.media_type == MediaType::Movie
            && item.source == "tmdb"
            && item.custom_rank.is_none()
            && item.authors.is_none()
            && item.poster_path.is_none()
    }));

    let anime_manga = lists
        .detail(seeded[2].id)
        .await
        .expect("read Anime & Manga")
        .expect("Anime & Manga exists");
    assert_eq!(
        anime_manga.watchlist.watchlist.item_order_mode,
        ItemOrderMode::Release
    );
    assert_eq!(anime_manga.watchlist.stats.total_items, 7);
    assert_eq!(anime_manga.watchlist.stats.watched_items, 1);
    assert!(
        anime_manga
            .items
            .iter()
            .all(|item| item.custom_rank.is_none() && item.poster_path.is_none())
    );
    let manga_authors: Vec<(&str, Option<&Authors>)> = anime_manga
        .items
        .iter()
        .filter(|item| item.media_type == MediaType::Manga)
        .map(|item| (item.title.as_str(), item.authors.as_ref()))
        .collect();
    assert_eq!(
        manga_authors,
        vec![
            ("Berserk", Some(&Authors(vec!["Kentaro Miura".to_owned()]))),
            (
                "Vagabond",
                Some(&Authors(vec!["Takehiko Inoue".to_owned()]))
            ),
            (
                "Chainsaw Man",
                Some(&Authors(vec!["Tatsuki Fujimoto".to_owned()]))
            ),
        ]
    );
    assert!(
        anime_manga
            .items
            .iter()
            .filter(|item| item.media_type == MediaType::Anime)
            .all(|item| item.source == "tmdb"
                && item.runtime == Some(24)
                && item.authors.is_none())
    );

    let reading_list = lists
        .detail(seeded[3].id)
        .await
        .expect("read Reading List")
        .expect("Reading List exists");
    assert_eq!(
        reading_list.watchlist.watchlist.item_order_mode,
        ItemOrderMode::Custom
    );
    assert_eq!(reading_list.watchlist.stats.total_items, 4);
    assert_eq!(reading_list.watchlist.stats.watched_items, 1);
    let ranks: Vec<Option<i64>> = reading_list
        .items
        .iter()
        .map(|item| item.custom_rank)
        .collect();
    assert_eq!(ranks, vec![Some(1), Some(2), Some(3), Some(4)]);
    let book_authors: Vec<(&str, Option<&Authors>)> = reading_list
        .items
        .iter()
        .map(|item| (item.title.as_str(), item.authors.as_ref()))
        .collect();
    assert_eq!(
        book_authors,
        vec![
            (
                "The Name of the Wind",
                Some(&Authors(vec!["Patrick Rothfuss".to_owned()]))
            ),
            (
                "The Way of Kings",
                Some(&Authors(vec!["Brandon Sanderson".to_owned()]))
            ),
            ("Dune", Some(&Authors(vec!["Frank Herbert".to_owned()]))),
            (
                "Project Hail Mary",
                Some(&Authors(vec!["Andy Weir".to_owned()]))
            ),
        ]
    );
    assert!(reading_list.items.iter().all(|item| {
        item.media_type == MediaType::Book
            && item.source == "google_books"
            && item.runtime.is_none()
            && item.poster_path.is_none()
    }));
}

#[tokio::test]
async fn seed_preview_assigns_monotonic_unpaused_non_cooling_rotation_positions() {
    let temp = TempDatabase::fresh("rotation");
    let database = open_database(&temp.0).await.expect("open database");

    let SeedOutcome::Seeded(seeded) = seed_preview(&database).await.expect("seed preview") else {
        panic!("expected seeded outcome");
    };
    let lists = Watchlists(database);

    let mut positions = Vec::with_capacity(seeded.len());
    for entry in &seeded {
        let record = lists
            .record(entry.id)
            .await
            .expect("read watchlist record")
            .expect("watchlist record exists");
        assert_eq!(record.paused_at, None);
        let position = record
            .last_watched_at
            .as_deref()
            .expect("last_watched_at set");
        assert_eq!(record.rotation_entry_position.as_deref(), Some(position));
        positions.push(position.to_owned());
    }
    assert!(
        positions.windows(2).all(|pair| pair[0] < pair[1]),
        "expected strictly increasing rotation timestamps, got {positions:?}"
    );

    let lineups = read_lineups(&lists).await.expect("read lineups");
    let eligible_names = |target: SystemLineupKey| -> Vec<&str> {
        lineups
            .iter()
            .find_map(|lineup| match lineup {
                Lineup::System(system) if system.system_key == target => Some(
                    system
                        .eligible_watchlists
                        .iter()
                        .map(|summary| summary.watchlist.name.as_str())
                        .collect(),
                ),
                _ => None,
            })
            .expect("system lineup present")
    };

    assert_eq!(
        eligible_names(SystemLineupKey::Movie),
        vec!["Marvel Cinematic Universe", "Star Wars"]
    );
    assert_eq!(
        eligible_names(SystemLineupKey::Comic),
        vec!["Anime & Manga"]
    );
    assert_eq!(eligible_names(SystemLineupKey::Book), vec!["Reading List"]);
}

#[tokio::test]
async fn seed_preview_skips_when_already_seeded() {
    let temp = TempDatabase::fresh("already-seeded");
    let database = open_database(&temp.0).await.expect("open database");

    let first = seed_preview(&database).await.expect("first seed");
    assert!(matches!(first, SeedOutcome::Seeded(ref items) if items.len() == 4));

    let second = seed_preview(&database).await.expect("second seed");
    assert_eq!(
        second,
        SeedOutcome::Skipped {
            existing_watchlists: 4
        }
    );

    let lists = Watchlists(database);
    let summaries = lists.all_summaries().await.expect("read summaries");
    assert_eq!(summaries.len(), 4);
    let total_items: i64 = summaries
        .iter()
        .map(|summary| summary.stats.total_items)
        .sum();
    assert_eq!(total_items, 27);
}

#[tokio::test]
async fn seed_preview_skips_when_existing_watchlist_is_present() {
    let temp = TempDatabase::fresh("existing");
    let database = open_database(&temp.0).await.expect("open database");
    let lists = Watchlists(database.clone());

    lists
        .create_watchlist(NewWatchlist {
            name: "Existing List".to_owned(),
            description: None,
            item_order_mode: None,
        })
        .await
        .expect("create existing watchlist");

    let outcome = seed_preview(&database).await.expect("seed preview");
    assert_eq!(
        outcome,
        SeedOutcome::Skipped {
            existing_watchlists: 1
        }
    );

    let summaries = lists.all_summaries().await.expect("read summaries");
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].watchlist.name, "Existing List");
}

#[tokio::test]
async fn seed_preview_movies_use_canonical_tmdb_ids_for_duplicate_detection() {
    let temp = TempDatabase::fresh("movie-dedup");
    let database = open_database(&temp.0).await.expect("open database");

    let SeedOutcome::Seeded(seeded) = seed_preview(&database).await.expect("seed preview") else {
        panic!("expected seeded outcome");
    };
    let lists = Watchlists(database);
    let mcu_id = seeded[0].id;
    let star_wars_id = seeded[1].id;

    for watchlist_id in [mcu_id, star_wars_id] {
        let detail = lists
            .detail(watchlist_id)
            .await
            .expect("read seeded movie watchlist")
            .expect("seeded movie watchlist exists");
        assert!(
            detail.items.iter().all(|item| !item.tmdb_id.is_empty()
                && item.tmdb_id.bytes().all(|byte| byte.is_ascii_digit())),
            "expected canonical numeric TMDB IDs in {}",
            detail.watchlist.watchlist.name
        );
    }

    let providers = Providers::tmdb_only(Arc::new(TmdbClient::with_key(
        FixtureTransport::new(vec![]),
        Some("test-key".to_owned()),
    )));
    let result = add_provider_media(
        &lists,
        &providers,
        &MediaAddition::Movie {
            watchlist_id: mcu_id,
            tmdb_id: 1726,
            insertion: None,
        },
    )
    .await;
    assert_eq!(
        result,
        WatchlistWriteResult::Duplicate {
            message: "Already in watchlist".to_owned(),
        }
    );

    let mcu = lists
        .detail(mcu_id)
        .await
        .expect("read MCU after duplicate add")
        .expect("MCU exists");
    assert_eq!(mcu.watchlist.stats.total_items, 9);
    assert_eq!(mcu.watchlist.stats.watched_items, 6);
}

#[cfg(unix)]
mod binary_startup {
    use super::TempDatabase;
    use serde_json::Value;
    use std::{
        io::{BufRead, BufReader, Read},
        path::Path,
        process::{Child, Command, ExitStatus, Stdio},
        sync::{Arc, Mutex},
        thread::{self, JoinHandle},
        time::{Duration, Instant},
    };

    struct RunningServer {
        child: Option<Child>,
        port: u16,
        stderr_log: Arc<Mutex<String>>,
        stdout_reader: Option<JoinHandle<()>>,
        stderr_reader: Option<JoinHandle<()>>,
    }

    impl Drop for RunningServer {
        fn drop(&mut self) {
            if let Some(child) = self.child.as_mut() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    impl RunningServer {
        async fn start(database_path: &Path, seed_on_startup: Option<&str>) -> Self {
            let port = reserve_port();
            let stdout_log = Arc::new(Mutex::new(String::new()));
            let stderr_log = Arc::new(Mutex::new(String::new()));
            let binary = std::env::var("CARGO_BIN_EXE_janus-v2")
                .or_else(|_| std::env::var("CARGO_BIN_EXE_janus_v2"))
                .expect("janus-v2 binary path");
            let mut command = Command::new(binary);
            command
                .env("DATABASE_URL", database_path)
                .env("JANUS_V2_BIND", format!("127.0.0.1:{port}"))
                .env_remove("SEED_ON_STARTUP")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            if let Some(value) = seed_on_startup {
                command.env("SEED_ON_STARTUP", value);
            }
            let mut child = command.spawn().expect("spawn janus-v2");
            let stdout_reader = drain(child.stdout.take().expect("stdout"), stdout_log);
            let stderr_reader = drain(
                child.stderr.take().expect("stderr"),
                Arc::clone(&stderr_log),
            );
            wait_until_live(port, &mut child, &stderr_log).await;
            Self {
                child: Some(child),
                port,
                stderr_log,
                stdout_reader: Some(stdout_reader),
                stderr_reader: Some(stderr_reader),
            }
        }

        async fn fetch_watchlist_names(&self) -> Vec<String> {
            let client = reqwest::Client::new();
            let response = client
                .get(format!("http://127.0.0.1:{}/watchlists", self.port))
                .header(reqwest::header::ACCEPT, "application/json")
                .send()
                .await
                .expect("GET /watchlists");
            assert_eq!(response.status(), reqwest::StatusCode::OK);
            let body: Value = response.json().await.expect("parse watchlists JSON");
            body["sections"]
                .as_array()
                .expect("sections array")
                .iter()
                .flat_map(|section| {
                    section["cards"]
                        .as_array()
                        .expect("cards array")
                        .iter()
                        .map(|card| card["name"].as_str().expect("card name").to_owned())
                })
                .collect()
        }

        fn stop(mut self) -> String {
            let mut child = self.child.take().expect("child process");
            let kill = Command::new("kill")
                .args(["-s", "TERM", &child.id().to_string()])
                .status()
                .expect("send SIGTERM");
            assert!(
                kill.success(),
                "kill failed\n{}",
                log_text(&self.stderr_log)
            );
            let status = wait_for_exit(&mut child, Duration::from_secs(5), &self.stderr_log);
            if let Some(reader) = self.stdout_reader.take() {
                let _ = reader.join();
            }
            if let Some(reader) = self.stderr_reader.take() {
                let _ = reader.join();
            }
            let log = log_text(&self.stderr_log);
            assert_eq!(
                shell_exit_code(status),
                Some(0),
                "SIGTERM should exit 0\n{log}"
            );
            log
        }
    }

    fn reserve_port() -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("reserve port");
        listener.local_addr().expect("local addr").port()
    }

    fn drain(pipe: impl Read + Send + 'static, log: Arc<Mutex<String>>) -> JoinHandle<()> {
        thread::spawn(move || {
            let mut reader = BufReader::new(pipe);
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                log.lock().expect("log lock").push_str(&line);
                line.clear();
            }
        })
    }

    fn log_text(log: &Arc<Mutex<String>>) -> String {
        log.lock().expect("log lock").clone()
    }

    async fn wait_until_live(port: u16, child: &mut Child, log: &Arc<Mutex<String>>) {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(2))
            .build()
            .expect("http client");
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if let Some(status) = child.try_wait().expect("poll startup") {
                panic!(
                    "janus-v2 exited before listening: {:?}\n{}",
                    shell_exit_code(status),
                    log_text(log)
                );
            }
            if let Ok(response) = client
                .get(format!("http://127.0.0.1:{port}/health/live"))
                .send()
                .await
                && response.status() == reqwest::StatusCode::OK
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("timed out waiting for /health/live\n{}", log_text(log));
    }

    fn wait_for_exit(child: &mut Child, limit: Duration, log: &Arc<Mutex<String>>) -> ExitStatus {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if let Some(status) = child.try_wait().expect("poll shutdown") {
                return status;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!(
            "janus-v2 did not exit within {limit:?} after SIGTERM\n{}",
            log_text(log)
        );
    }

    fn shell_exit_code(status: ExitStatus) -> Option<i32> {
        use std::os::unix::process::ExitStatusExt;
        status
            .code()
            .or_else(|| status.signal().map(|signal| 128 + signal))
    }

    #[tokio::test]
    async fn binary_seeds_empty_database_when_seed_on_startup_is_true_and_skips_on_restart() {
        let temp = TempDatabase::fresh("bin-true");

        let first = RunningServer::start(&temp.0, Some("true")).await;
        let first_names = first.fetch_watchlist_names().await;
        assert_eq!(
            first_names,
            vec![
                "Marvel Cinematic Universe",
                "Star Wars",
                "Anime & Manga",
                "Reading List",
            ]
        );
        let first_stderr = first.stop();
        assert!(
            first_stderr.contains("Seeded 4 watchlist(s):"),
            "expected seeded log on first boot, got:\n{first_stderr}"
        );

        let second = RunningServer::start(&temp.0, Some("true")).await;
        let second_names = second.fetch_watchlist_names().await;
        assert_eq!(second_names, first_names);
        let second_stderr = second.stop();
        assert!(
            second_stderr.contains("Seed skipped: 4 watchlist(s) already present."),
            "expected skip log on restart, got:\n{second_stderr}"
        );
    }

    #[tokio::test]
    async fn binary_leaves_database_empty_when_seed_on_startup_is_not_true() {
        let temp = TempDatabase::fresh("bin-false");

        let server = RunningServer::start(&temp.0, Some("false")).await;
        let names = server.fetch_watchlist_names().await;
        assert!(names.is_empty(), "expected 0 watchlists, got {names:?}");
        let stderr = server.stop();
        assert!(
            !stderr.contains("Seeded") && !stderr.contains("Seed skipped"),
            "expected no seed log when SEED_ON_STARTUP=false, got:\n{stderr}"
        );
    }

    #[tokio::test]
    async fn binary_leaves_database_empty_when_seed_on_startup_is_unset() {
        let temp = TempDatabase::fresh("bin-unset");

        let server = RunningServer::start(&temp.0, None).await;
        let names = server.fetch_watchlist_names().await;
        assert!(names.is_empty(), "expected 0 watchlists, got {names:?}");
        let stderr = server.stop();
        assert!(
            !stderr.contains("Seeded") && !stderr.contains("Seed skipped"),
            "expected no seed log when SEED_ON_STARTUP is unset, got:\n{stderr}"
        );
    }
}
