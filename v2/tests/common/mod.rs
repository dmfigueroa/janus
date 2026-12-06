#![allow(dead_code)]

pub mod mcp_contract;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use sea_orm::{ConnectOptions, ConnectionTrait, Database, DbBackend, Statement};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tower::ServiceExt;

static NEXT: AtomicUsize = AtomicUsize::new(0);
static TEMPLATE: OnceLock<PathBuf> = OnceLock::new();

pub struct Fixture(pub PathBuf);

impl Fixture {
    pub fn empty() -> Self {
        Self(std::env::temp_dir().join(format!(
            "janus-v2-{}-{}.db",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )))
    }

    pub async fn v1() -> Self {
        let fixture = Self::empty();
        std::fs::copy(template(), &fixture.0).expect("copy migrated template");
        fixture.set_wal().await;
        fixture
    }

    async fn set_wal(&self) {
        let path = self.0.clone();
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
                    .create_if_missing(false)
                    .read_only(false)
            });
        let database = Database::connect(options).await.unwrap();
        let mode = database
            .query_one_raw(Statement::from_string(
                DbBackend::Sqlite,
                "PRAGMA journal_mode = WAL".to_owned(),
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get_by_index::<String>(0)
            .unwrap();
        assert_eq!(
            mode, "wal",
            "per-test copy must be WAL before the test opens it"
        );
        database.close().await.unwrap();
    }
}

impl Drop for Fixture {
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

fn template() -> &'static Path {
    TEMPLATE.get_or_init(publish_template)
}

fn publish_template() -> PathBuf {
    let path = std::env::temp_dir().join(format!("janus-v2-template-{}.db", std::process::id()));
    for suffix in ["", "-wal", "-shm", "-journal"] {
        remove_database_file(&path, suffix);
    }
    // OnceLock may initialize while a tokio test runtime is active. Build the
    // migrated template on a fresh thread so open_database can own its runtime.
    let migrate_path = path.clone();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("fixture runtime");
        runtime.block_on(async {
            janus_v2::open_database(&migrate_path)
                .await
                .expect("v2 migrator must create the fixture template")
                .close()
                .await
                .expect("close migrated template");
        });
    })
    .join()
    .expect("fixture migrate thread");
    let status = Command::new(node_binary())
        .arg(fixture_script())
        .arg(&path)
        .arg("publish-template")
        .status()
        .unwrap();
    assert!(
        status.success(),
        "fixture seeding requires installed pnpm dependencies and the supported Node ABI"
    );
    for suffix in ["-wal", "-shm"] {
        let mut sidecar = path.as_os_str().to_os_string();
        sidecar.push(suffix);
        assert!(
            !PathBuf::from(&sidecar).exists(),
            "template must not keep a {suffix} sidecar"
        );
    }
    let bytes = std::fs::read(&path).unwrap();
    let write_version = bytes.get(18).copied();
    assert_eq!(
        write_version,
        Some(1),
        "template must stay in DELETE journal mode, write version {write_version:?}"
    );
    path
}

fn node_binary() -> String {
    std::env::var("JANUS_TEST_NODE").unwrap_or_else(|_| "node".into())
}

fn fixture_script() -> PathBuf {
    PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/create_v1_fixture.cjs"
    ))
}

fn hold_script() -> PathBuf {
    PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/hold_sqlite_lock.cjs"
    ))
}

pub fn change_database(path: &Path, action: &str) {
    assert!(
        Command::new(node_binary())
            .arg(fixture_script())
            .arg(path)
            .arg(action)
            .status()
            .unwrap()
            .success()
    );
}

pub fn change_v1(fixture: &Fixture, action: &str) {
    change_database(&fixture.0, action);
}

pub async fn body(response: axum::response::Response) -> String {
    String::from_utf8(
        response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap()
}

pub async fn rpc(
    app: &axum::Router,
    message: Value,
    session: Option<&str>,
) -> axum::response::Response {
    let mut request = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("host", "localhost:3001");
    if let Some(session) = session {
        request = request.header("mcp-session-id", session);
    }
    app.clone()
        .oneshot(request.body(Body::from(message.to_string())).unwrap())
        .await
        .unwrap()
}

pub async fn result(response: axum::response::Response) -> Value {
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "application/json");
    serde_json::from_str::<Value>(&body(response).await).unwrap()["result"].clone()
}

pub async fn mcp_session(app: &axum::Router, client_name: &str) -> String {
    let response = rpc(
        app,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": {"name": client_name, "version": "1"}
            }
        }),
        None,
    )
    .await;
    let session = response.headers()["mcp-session-id"]
        .to_str()
        .unwrap()
        .to_owned();
    result(response).await;
    session
}

pub async fn schema_snapshot(database: &sea_orm::DatabaseConnection) -> Vec<String> {
    database
        .query_all_raw(Statement::from_string(
            DbBackend::Sqlite,
            "SELECT type, name, tbl_name, sql FROM sqlite_master \
             WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name"
                .to_owned(),
        ))
        .await
        .unwrap()
        .iter()
        .map(|row| {
            format!(
                "{}|{}|{}|{}",
                row.try_get::<String>("", "type").unwrap(),
                row.try_get::<String>("", "name").unwrap(),
                row.try_get::<String>("", "tbl_name").unwrap(),
                row.try_get::<Option<String>>("", "sql")
                    .unwrap()
                    .unwrap_or_default()
            )
        })
        .collect()
}

pub struct SqliteLock {
    child: Option<Child>,
}

impl SqliteLock {
    pub fn acquire(path: &Path, mode: &str) -> Self {
        assert!(
            matches!(mode, "exclusive" | "immediate"),
            "unknown sqlite lock mode: {mode}"
        );
        let child = Command::new(node_binary())
            .arg(hold_script())
            .arg(path)
            .arg(mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lock = Self { child: Some(child) };
        let mut ready = String::new();
        BufReader::new(lock.child.as_mut().unwrap().stdout.take().unwrap())
            .read_line(&mut ready)
            .unwrap();
        assert_eq!(
            ready.trim(),
            "locked",
            "sqlite lock handshake, got {ready:?}"
        );
        lock
    }

    pub fn release(mut self) {
        let status = self.finish();
        assert!(status.success(), "sqlite lock exited {status}");
    }

    fn finish(&mut self) -> ExitStatus {
        let mut child = self.child.take().unwrap();
        drop(child.stdin.take());
        child.wait().unwrap()
    }
}

impl Drop for SqliteLock {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            drop(child.stdin.take());
            let _ = child.wait();
        }
    }
}

pub struct HeldWrite {
    child: Option<Child>,
    stdout: BufReader<std::process::ChildStdout>,
}

impl HeldWrite {
    pub fn watch_all(path: &Path) -> Self {
        let mut child = Command::new(node_binary())
            .arg(hold_script())
            .arg(path)
            .arg("watch-all")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        assert_eq!(
            line.trim(),
            "holding",
            "watch-all did not hold, got {line:?}"
        );
        Self {
            child: Some(child),
            stdout,
        }
    }

    pub fn commit(mut self) {
        let mut child = self.child.take().unwrap();
        child.stdin.take().unwrap().write_all(b"x").unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        let status = child.wait().unwrap();
        assert_eq!(
            line.trim(),
            "committed",
            "watch-all did not commit, got {line:?}"
        );
        assert!(status.success(), "watch-all holder exited {status}");
    }
}

impl Drop for HeldWrite {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
