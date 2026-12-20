use fantoccini::{Client, ClientBuilder};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement, Value as DbValue};
use serde_json::{Map, Value, json};
use std::{
    net::TcpListener,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Mutex, OnceLock, mpsc},
    thread,
    time::Duration,
};

static SHARED_SERVER: OnceLock<String> = OnceLock::new();
static MANAGED_DRIVER: OnceLock<Mutex<Option<ManagedDriver>>> = OnceLock::new();

struct ManagedDriver {
    url: String,
    child: Child,
}

impl Drop for ManagedDriver {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Boots one shared in-process `janus-v2` HTTP server on a dedicated background
/// thread/runtime so it stays alive across all `#[tokio::test]` runtimes.
pub async fn base_url() -> &'static str {
    SHARED_SERVER
        .get_or_init(|| {
            let (ready_tx, ready_rx) = mpsc::channel();
            thread::spawn(move || {
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                    .expect("shared browser smoke runtime");
                runtime.block_on(async move {
                    let database = janus_v2::open_in_memory_database()
                        .await
                        .expect("open in-memory browser smoke db");
                    seed_browser_fixture(&database).await;
                    let app = janus_v2::database_router(database);
                    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                        .await
                        .expect("bind browser smoke port");
                    let address = listener.local_addr().expect("browser smoke local addr");
                    let _ = ready_tx.send(format!("http://127.0.0.1:{}", address.port()));
                    let _ = axum::serve(listener, app).await;
                });
            });
            ready_rx.recv().expect("shared browser smoke server ready")
        })
        .as_str()
}

pub async fn open_client() -> Client {
    let driver_url = webdriver_url().await;
    let browser = std::env::var("WEBDRIVER_BROWSER").unwrap_or_else(|_| "chrome".to_owned());
    let capabilities = match browser.as_str() {
        "firefox" => firefox_capabilities(),
        _ => chrome_capabilities(),
    };
    ClientBuilder::new(hyper_util::client::legacy::connect::HttpConnector::new())
        .capabilities(capabilities)
        .connect(&driver_url)
        .await
        .unwrap_or_else(|error| {
            panic!(
                "failed to connect to WebDriver at {driver_url} ({browser}): {error}. \
                 Set WEBDRIVER_URL or install chromedriver/geckodriver on PATH."
            )
        })
}

/// Resizes the browser window so `window.innerWidth x window.innerHeight` matches
/// the requested viewport dimensions cleanly in headless Chrome/Firefox.
pub async fn set_viewport(client: &Client, width: u32, height: u32) {
    client
        .set_window_size(width, height)
        .await
        .expect("initial set_window_size");
    let frame = client
        .execute(
            "return { dw: window.outerWidth - window.innerWidth, dh: window.outerHeight - window.innerHeight };",
            vec![],
        )
        .await
        .expect("read window frame chrome");
    let dw = frame["dw"].as_i64().unwrap_or(0).max(0) as u32;
    let dh = frame["dh"].as_i64().unwrap_or(0).max(0) as u32;
    if dw > 0 || dh > 0 {
        client
            .set_window_size(width + dw, height + dh)
            .await
            .expect("compensated set_window_size");
    }
}

pub async fn wait_until<F, Fut>(timeout: Duration, description: &str, mut condition: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = tokio::time::Instant::now() + timeout;
    while tokio::time::Instant::now() < deadline {
        if condition().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(75)).await;
    }
    panic!("timed out after {timeout:?} waiting for: {description}");
}

async fn webdriver_url() -> String {
    if let Ok(url) = std::env::var("WEBDRIVER_URL")
        && !url.trim().is_empty()
    {
        return url;
    }
    let browser = std::env::var("WEBDRIVER_BROWSER").unwrap_or_else(|_| "chrome".to_owned());
    let slot = MANAGED_DRIVER.get_or_init(|| Mutex::new(None));
    let url = {
        let mut guard = slot.lock().expect("driver lock");
        if let Some(driver) = guard.as_ref() {
            driver.url.clone()
        } else {
            let port = reserve_port();
            let (binary, args) = if browser == "firefox" {
                ("geckodriver", vec![format!("--port={port}")])
            } else {
                ("chromedriver", vec![format!("--port={port}")])
            };
            let child = Command::new(binary)
                .args(&args)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap_or_else(|error| {
                    panic!(
                        "failed to spawn `{binary}`: {error}. \
                         Install `{binary}` on PATH or set WEBDRIVER_URL."
                    )
                });
            let url = format!("http://127.0.0.1:{port}");
            *guard = Some(ManagedDriver {
                url: url.clone(),
                child,
            });
            url
        }
    };
    wait_for_driver_ready(&url).await;
    url
}

async fn wait_for_driver_ready(url: &str) {
    let http = reqwest::Client::new();
    let status_url = format!("{url}/status");
    wait_until(Duration::from_secs(15), "WebDriver /status ready", || {
        let http = http.clone();
        let status_url = status_url.clone();
        async move {
            http.get(&status_url)
                .send()
                .await
                .is_ok_and(|response| response.status().is_success())
        }
    })
    .await;
}

fn reserve_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("reserve webdriver port");
    listener.local_addr().expect("webdriver port").port()
}

fn chrome_capabilities() -> Map<String, Value> {
    let mut chrome_options = Map::new();
    chrome_options.insert(
        "args".to_owned(),
        json!([
            "--headless=new",
            "--no-sandbox",
            "--disable-dev-shm-usage",
            "--disable-gpu",
            "--window-size=1280,900"
        ]),
    );
    if let Some(binary) = detect_chrome_binary() {
        chrome_options.insert("binary".to_owned(), json!(binary.to_string_lossy()));
    }
    let mut caps = Map::new();
    caps.insert(
        "goog:chromeOptions".to_owned(),
        Value::Object(chrome_options),
    );
    caps
}

fn firefox_capabilities() -> Map<String, Value> {
    let mut caps = Map::new();
    caps.insert(
        "moz:firefoxOptions".to_owned(),
        json!({ "args": ["-headless"] }),
    );
    caps
}

fn detect_chrome_binary() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("CHROME_BINARY")
        && !explicit.trim().is_empty()
    {
        return Some(PathBuf::from(explicit));
    }
    let home = std::env::var_os("HOME")?;
    let cache = PathBuf::from(home).join(".cache/ms-playwright");
    let entries = std::fs::read_dir(cache).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.starts_with("chromium-") {
            let candidate = entry.path().join("chrome-linux64/chrome");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

async fn seed_browser_fixture(database: &DatabaseConnection) {
    execute(
        database,
        "INSERT INTO watchlists(id, name, description, item_order_mode, last_watched_at) \
         VALUES(41, 'Custom Smoke Collection', 'Browser smoke custom list', 'custom', '2024-01-01 00:00:00.000')",
        vec![],
    )
    .await;
    let insert_item = "INSERT INTO watchlist_items(\
        id, watchlist_id, tmdb_id, source, media_type, title, parent_id, parent_title, \
        episode, custom_rank, is_watched, authors, release_date, poster_path\
    ) VALUES(?, ?, ?, 'tmdb', ?, ?, ?, ?, ?, ?, ?, NULL, ?, NULL)";
    execute(
        database,
        insert_item,
        vec![
            101_i64.into(),
            41_i64.into(),
            "smoke-1".into(),
            "episode".into(),
            "A deliberately long multi-line episode title for vertical centering and contrast verification".into(),
            "show-1".into(),
            "Severance Extended Title Series Name".into(),
            "1".into(),
            1_i64.into(),
            0_i64.into(),
            "2020-01-02".into(),
        ],
    )
    .await;
    execute(
        database,
        insert_item,
        vec![
            102_i64.into(),
            41_i64.into(),
            "smoke-2".into(),
            "episode".into(),
            "Second Watched Episode".into(),
            "show-1".into(),
            "Severance Extended Title Series Name".into(),
            "2".into(),
            2_i64.into(),
            1_i64.into(),
            "2020-02-02".into(),
        ],
    )
    .await;
    execute(
        database,
        insert_item,
        vec![
            103_i64.into(),
            41_i64.into(),
            "smoke-3".into(),
            "movie".into(),
            "Third Unwatched Movie".into(),
            DbValue::String(None),
            DbValue::String(None),
            DbValue::String(None),
            3_i64.into(),
            0_i64.into(),
            "2021-05-01".into(),
        ],
    )
    .await;

    // Seed 60 active watchlists so /watchlists exercises responsive grid density
    // AND appends a continuation page via #browse-more infinite scroll (> 50).
    for index in 0_i64..60 {
        let watchlist_id = 100 + index;
        let stamp = format!("2024-01-01 {:02}:{:02}:00.000", index / 60, index % 60);
        execute(
            database,
            "INSERT INTO watchlists(id, name, description, item_order_mode, last_watched_at) \
             VALUES(?, ?, 'Layout fixture', 'release', ?)",
            vec![
                watchlist_id.into(),
                format!("Layout list {}", index + 1).into(),
                stamp.into(),
            ],
        )
        .await;
        execute(
            database,
            insert_item,
            vec![
                (watchlist_id * 10).into(),
                watchlist_id.into(),
                format!("layout-{watchlist_id}-0").into(),
                "movie".into(),
                format!("Layout item {}.1", index + 1).into(),
                DbValue::String(None),
                DbValue::String(None),
                DbValue::String(None),
                DbValue::BigInt(None),
                0_i64.into(),
                "2022-01-01".into(),
            ],
        )
        .await;
    }
}

async fn execute(database: &DatabaseConnection, sql: &str, values: Vec<DbValue>) {
    database
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            sql,
            values,
        ))
        .await
        .expect("seed browser fixture SQL");
}
