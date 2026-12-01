use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use janus_v2::addition::{
    CustomItemAddition, CustomItemKind, InsertionIntent, InsertionPosition, WatchlistWriteResult,
    WriteFailure, add_custom_item, custom_parent_id,
};
use janus_v2::{ItemTitle, ReleaseDate, Watchlists};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};
use tower::ServiceExt;

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn v1() -> Self {
        let path = std::env::temp_dir().join(format!(
            "janus-v2-custom-add-{}-{}.db",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let status = Command::new(std::env::var("JANUS_TEST_NODE").unwrap_or("node".into()))
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/create_v1_fixture.cjs"
            ))
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success(), "v1 fixture creation failed");
        Self(path)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        for suffix in ["-wal", "-shm"] {
            let mut sidecar = self.0.as_os_str().to_os_string();
            sidecar.push(suffix);
            let _ = std::fs::remove_file(sidecar);
        }
    }
}

struct Harness {
    database: DatabaseConnection,
    app: axum::Router,
    session: String,
    _fixture: Fixture,
}

impl Harness {
    async fn new() -> Self {
        let fixture = Fixture::v1();
        let database = janus_v2::open_database(&fixture.0).await.unwrap();
        let app = janus_v2::database_router(database.clone());
        let session = init_session(&app).await;
        Self {
            database,
            app,
            session,
            _fixture: fixture,
        }
    }
}

async fn init_session(app: &axum::Router) -> String {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/mcp")
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .header("host", "localhost:3001")
                .body(Body::from(
                    json!({
                        "jsonrpc": "2.0",
                        "id": 1,
                        "method": "initialize",
                        "params": {
                            "protocolVersion": "2025-03-26",
                            "capabilities": {},
                            "clientInfo": {"name": "janus-custom-test", "version": "0"}
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let session = response
        .headers()
        .get("mcp-session-id")
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let _ = response.into_body().collect().await.unwrap();
    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/mcp")
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .header("host", "localhost:3001")
                .header("mcp-session-id", &session)
                .body(Body::from(
                    json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    session
}

async fn call_custom(harness: &Harness, arguments: Value) -> Value {
    let response = harness
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/mcp")
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .header("host", "localhost:3001")
                .header("mcp-session-id", &harness.session)
                .body(Body::from(
                    json!({
                        "jsonrpc": "2.0",
                        "id": 2,
                        "method": "tools/call",
                        "params": {
                            "name": "add_custom_items_to_watchlists",
                            "arguments": arguments
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

async fn query(database: &DatabaseConnection, sql: &str) -> Vec<sea_orm::QueryResult> {
    database
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            sql,
            vec![],
        ))
        .await
        .unwrap()
}

async fn execute(database: &DatabaseConnection, sql: &str) {
    database
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            sql,
            vec![],
        ))
        .await
        .unwrap();
}

#[test]
fn custom_parent_id_matches_v1_uri_encoding() {
    assert_eq!(custom_parent_id("Local Series"), "custom:local%20series");
    assert_eq!(custom_parent_id("A B"), "custom:a%20b");
    assert_eq!(custom_parent_id("A-B"), "custom:a-b");
    assert_eq!(
        custom_parent_id("Café 東京"),
        "custom:caf%C3%A9%20%E6%9D%B1%E4%BA%AC"
    );
    assert_eq!(custom_parent_id("Bob's (1)!"), "custom:bob's%20(1)!");
}

#[tokio::test]
async fn mcp_custom_items_persist_fields_unicode_and_distinct_ids() {
    let harness = Harness::new().await;

    let payload = call_custom(
        &harness,
        json!({
            "items": [
                {
                    "watchlistId": 42,
                    "title": "Local Screening",
                    "mediaType": "movie",
                    "year": "2025",
                    "releaseDate": "2025-02-03"
                },
                {
                    "watchlistId": 42,
                    "title": "Local Screening",
                    "mediaType": "movie",
                    "year": "2025"
                },
                {
                    "watchlistId": 42,
                    "title": "Pilot",
                    "mediaType": "episode",
                    "parentTitle": "Café 東京",
                    "episode": "S01E01",
                    "releaseDate": "2026-10-04"
                }
            ]
        }),
    )
    .await;

    let results = payload["result"]["structuredContent"]["results"]
        .as_array()
        .unwrap();
    assert_eq!(results.len(), 3);
    assert!(
        results
            .iter()
            .all(|row| row["code"] == "added" && row["affectedCount"] == 1)
    );

    let rows = query(
        &harness.database,
        "SELECT tmdb_id, source, media_type, title, parent_id, parent_title, episode, release_date, runtime, is_watched \
         FROM watchlist_items WHERE watchlist_id = 42 ORDER BY id ASC",
    )
    .await;
    assert_eq!(rows.len(), 3);
    let first_id: String = rows[0].try_get("", "tmdb_id").unwrap();
    let second_id: String = rows[1].try_get("", "tmdb_id").unwrap();
    assert!(first_id.starts_with("custom-"));
    assert!(second_id.starts_with("custom-"));
    assert_ne!(first_id, second_id);
    assert_eq!(
        rows[0]
            .try_get::<Option<String>>("", "release_date")
            .unwrap(),
        Some("2025-02-03".into())
    );
    assert_eq!(rows[0].try_get::<i64>("", "runtime").unwrap(), 0);
    assert_eq!(rows[0].try_get::<i64>("", "is_watched").unwrap(), 0);
    assert_eq!(
        rows[2].try_get::<Option<String>>("", "parent_id").unwrap(),
        Some("custom:caf%C3%A9%20%E6%9D%B1%E4%BA%AC".into())
    );
    assert_eq!(
        rows[2].try_get::<Option<String>>("", "episode").unwrap(),
        Some("S01E01".into())
    );
}

#[tokio::test]
async fn mcp_custom_batch_isolates_malformed_and_wrong_type_entries() {
    let harness = Harness::new().await;

    let payload = call_custom(
        &harness,
        json!({
            "items": [
                { "watchlistId": 42, "title": "Valid Book", "mediaType": "book", "year": "2020" },
                { "watchlistId": "bad", "title": "Wrong Watchlist Type", "mediaType": "game" },
                123,
                { "watchlistId": 42, "title": "Bad Date", "mediaType": "comic", "year": "20x5" }
            ]
        }),
    )
    .await;

    assert_ne!(payload["result"]["isError"], json!(true));
    let results = payload["result"]["structuredContent"]["results"]
        .as_array()
        .unwrap();
    assert_eq!(results.len(), 4);
    assert_eq!(results[0]["code"], json!("added"));
    assert_eq!(results[1]["code"], json!("validation_error"));
    assert!(results[1].get("watchlistId").is_none());
    assert_eq!(results[1]["mediaType"], json!("game"));
    assert_eq!(results[2]["code"], json!("validation_error"));
    assert_eq!(results[3]["code"], json!("validation_error"));
    assert_eq!(
        results[3]["message"],
        json!("Release date must be YYYY or YYYY-MM-DD.")
    );
}

#[tokio::test]
async fn custom_tv_checks_destination_before_unsupported() {
    let harness = Harness::new().await;
    let lists = Watchlists(harness.database.clone());

    let missing = add_custom_item(
        &lists,
        &CustomItemAddition {
            watchlist_id: 999_999,
            title: ItemTitle::parse("Missing TV").unwrap(),
            kind: CustomItemKind::UnsupportedTelevision,
            release_date: None,
            draft_id: None,
            insertion: InsertionIntent {
                position: None,
                reference_item_id: None,
            },
        },
    )
    .await;
    assert_eq!(missing.code(), "not_found");

    let needs_position = add_custom_item(
        &lists,
        &CustomItemAddition {
            watchlist_id: 41,
            title: ItemTitle::parse("Custom Order TV").unwrap(),
            kind: CustomItemKind::UnsupportedTelevision,
            release_date: None,
            draft_id: None,
            insertion: InsertionIntent {
                position: None,
                reference_item_id: None,
            },
        },
    )
    .await;
    assert_eq!(needs_position.code(), "insertion_choice_required");

    let unsupported = add_custom_item(
        &lists,
        &CustomItemAddition {
            watchlist_id: 42,
            title: ItemTitle::parse("Release TV").unwrap(),
            kind: CustomItemKind::UnsupportedTelevision,
            release_date: None,
            draft_id: None,
            insertion: InsertionIntent {
                position: None,
                reference_item_id: None,
            },
        },
    )
    .await;
    assert_eq!(unsupported.code(), "unsupported");
    assert_eq!(
        unsupported.message(),
        "TV shows must come from TMDB so Janus can expand them into episodes."
    );
}

#[tokio::test]
async fn stable_custom_id_deduplicates_without_advancing_timestamp() {
    let harness = Harness::new().await;
    let lists = Watchlists(harness.database.clone());
    let addition = CustomItemAddition {
        watchlist_id: 42,
        title: ItemTitle::parse("Stable Custom").unwrap(),
        kind: CustomItemKind::Movie,
        release_date: Some(ReleaseDate::parse("2026-05-14").unwrap()),
        draft_id: Some("custom-11111111-1111-4111-8111-111111111111".into()),
        insertion: InsertionIntent {
            position: None,
            reference_item_id: None,
        },
    };

    let first = add_custom_item(&lists, &addition).await;
    assert_eq!(first.code(), "added");
    assert_eq!(first.affected_count(), 1);

    execute(
        &harness.database,
        "UPDATE watchlists SET last_item_added_at = '2020-01-01 00:00:00' WHERE id = 42",
    )
    .await;

    let second = add_custom_item(&lists, &addition).await;
    assert_eq!(
        second,
        WatchlistWriteResult::Duplicate {
            message: "Already in watchlist".into()
        }
    );

    let stamp = query(
        &harness.database,
        "SELECT last_item_added_at FROM watchlists WHERE id = 42",
    )
    .await;
    assert_eq!(
        stamp[0]
            .try_get::<Option<String>>("", "last_item_added_at")
            .unwrap(),
        Some("2020-01-01 00:00:00".into())
    );
}

#[tokio::test]
async fn custom_order_rollback_leaves_existing_ranks_and_timestamps_intact() {
    let harness = Harness::new().await;
    let lists = Watchlists(harness.database.clone());
    let before_ranks: Vec<(i64, Option<i64>)> = query(
        &harness.database,
        "SELECT id, custom_rank FROM watchlist_items WHERE watchlist_id = 41 ORDER BY id ASC",
    )
    .await
    .into_iter()
    .map(|row| {
        (
            row.try_get("", "id").unwrap(),
            row.try_get("", "custom_rank").unwrap(),
        )
    })
    .collect();
    let before_added: Option<String> = query(
        &harness.database,
        "SELECT last_item_added_at FROM watchlists WHERE id = 41",
    )
    .await[0]
        .try_get("", "last_item_added_at")
        .unwrap();

    execute(
        &harness.database,
        "CREATE TRIGGER abort_custom_rank_update BEFORE UPDATE OF custom_rank ON watchlist_items \
         BEGIN SELECT RAISE(ABORT, 'simulated failure'); END;",
    )
    .await;

    let result = add_custom_item(
        &lists,
        &CustomItemAddition {
            watchlist_id: 41,
            title: ItemTitle::parse("Rolled Back").unwrap(),
            kind: CustomItemKind::Movie,
            release_date: Some(ReleaseDate::parse("2026").unwrap()),
            draft_id: None,
            insertion: InsertionIntent {
                position: Some(InsertionPosition::Beginning),
                reference_item_id: None,
            },
        },
    )
    .await;
    assert!(matches!(
        result,
        WatchlistWriteResult::Failed {
            code: WriteFailure::InternalError,
            ..
        }
    ));

    let after_ranks: Vec<(i64, Option<i64>)> = query(
        &harness.database,
        "SELECT id, custom_rank FROM watchlist_items WHERE watchlist_id = 41 ORDER BY id ASC",
    )
    .await
    .into_iter()
    .map(|row| {
        (
            row.try_get("", "id").unwrap(),
            row.try_get("", "custom_rank").unwrap(),
        )
    })
    .collect();
    let after_added: Option<String> = query(
        &harness.database,
        "SELECT last_item_added_at FROM watchlists WHERE id = 41",
    )
    .await[0]
        .try_get("", "last_item_added_at")
        .unwrap();

    assert_eq!(after_ranks, before_ranks);
    assert_eq!(after_added, before_added);
}
