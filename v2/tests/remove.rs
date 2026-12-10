use axum::{body::Body, http::Request};
use http_body_util::BodyExt;
use janus_v2::{
    Lineup, LineupReference, ParentRemovalPreview, RemovalResult, WatchlistLifecycle, Watchlists,
    create_custom_lineup, read_lineup, set_lineup_watchlists,
};
use sea_orm::{ConnectionTrait, DbBackend, Statement, Value};
use serde_json::{Value as Json, json};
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
            "janus-v2-remove-{}-{}.db",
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
        let mut wal = self.0.as_os_str().to_os_string();
        wal.push("-wal");
        let _ = std::fs::remove_file(wal);
        let mut shm = self.0.as_os_str().to_os_string();
        shm.push("-shm");
        let _ = std::fs::remove_file(shm);
    }
}

async fn lists(fixture: &Fixture) -> Watchlists {
    Watchlists(janus_v2::open_database(&fixture.0).await.unwrap())
}

async fn execute(lists: &Watchlists, sql: &str, values: Vec<Value>) {
    lists
        .0
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            sql,
            values,
        ))
        .await
        .unwrap();
}

async fn initialize_mcp(app: &axum::Router) -> String {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mcp")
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
                            "clientInfo": { "name": "test", "version": "1.0.0" }
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let session = response
        .headers()
        .get("mcp-session-id")
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mcp")
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .header("host", "localhost:3001")
                .header("mcp-session-id", &session)
                .body(Body::from(
                    json!({
                        "jsonrpc": "2.0",
                        "method": "notifications/initialized"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    session
}

async fn call_mcp(app: &axum::Router, session: &str, name: &str, arguments: Json) -> Json {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mcp")
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .header("host", "localhost:3001")
                .header("mcp-session-id", session)
                .body(Body::from(
                    json!({
                        "jsonrpc": "2.0",
                        "id": 2,
                        "method": "tools/call",
                        "params": { "name": name, "arguments": arguments }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn remove_item_preserves_custom_order_rotation_pause_lineup_and_derived_lifecycle() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;

    let lineup_id = create_custom_lineup(&lists, "Evening").await.unwrap();
    set_lineup_watchlists(&lists, LineupReference::Custom(lineup_id), &[41])
        .await
        .unwrap();
    execute(
        &lists,
        "UPDATE watchlists SET paused_at='2024-02-01 00:00:00', last_watched_at='2024-01-10 00:00:00', updated_at='2024-01-09 00:00:00' WHERE id=41",
        vec![],
    )
    .await;

    // Watchlist 41 custom ranks: 102 (rank 1, watched), 101 (rank 2, unwatched), 103 (rank 3, unwatched)
    let removed = lists.remove_item(41, 101).await.unwrap();
    assert_eq!(removed, RemovalResult { removed_count: 1 });
    assert_eq!(
        lists.remove_item(41, 101).await.unwrap(),
        RemovalResult { removed_count: 0 }
    );
    assert_eq!(
        lists.remove_item(42, 102).await.unwrap(),
        RemovalResult { removed_count: 0 }
    );

    let detail = lists.detail(41).await.unwrap().unwrap();
    let remaining_ids: Vec<i64> = detail.items.iter().map(|item| item.id).collect();
    assert_eq!(remaining_ids, vec![102, 103]);
    assert_eq!(
        detail.watchlist.watchlist.last_watched_at.as_deref(),
        Some("2024-01-10 00:00:00")
    );
    assert_eq!(
        detail.watchlist.watchlist.paused_at.as_deref(),
        Some("2024-02-01 00:00:00")
    );
    assert_eq!(
        detail.watchlist.watchlist.updated_at.as_deref(),
        Some("2024-01-09 00:00:00")
    );

    // Removing the last unwatched item makes the list Completed while keeping lineup membership.
    assert_eq!(
        lists.remove_item(41, 103).await.unwrap(),
        RemovalResult { removed_count: 1 }
    );
    let completed = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(completed.watchlist.stats.total_items, 1);
    assert_eq!(completed.watchlist.stats.watched_items, 1);
    assert_eq!(completed.watchlist.stats.progress, 100);
    assert_eq!(
        completed.watchlist.lifecycle(),
        WatchlistLifecycle::Completed
    );

    // Removing the final item makes the list Empty; custom lineup keeps it configured.
    assert_eq!(
        lists.remove_item(41, 102).await.unwrap(),
        RemovalResult { removed_count: 1 }
    );
    let empty = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(empty.watchlist.stats.total_items, 0);
    assert_eq!(empty.watchlist.lifecycle(), WatchlistLifecycle::Empty);

    let Some(Lineup::Custom(lineup)) = read_lineup(&lists, LineupReference::Custom(lineup_id))
        .await
        .unwrap()
    else {
        panic!("expected custom lineup");
    };
    assert_eq!(
        lineup
            .configured_watchlists
            .iter()
            .map(|summary| summary.watchlist.id)
            .collect::<Vec<_>>(),
        vec![41]
    );
    assert!(lineup.eligible_watchlists.is_empty());
}

#[tokio::test]
async fn remove_parent_and_preview_scope_to_watchlist_across_media_types_and_custom_parents() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;

    let custom_parent = "custom:caf%C3%A9%20chronicles";
    execute(
        &lists,
        "INSERT INTO watchlist_items \
         (watchlist_id, tmdb_id, source, media_type, title, parent_id, parent_title, season, episode, release_date, custom_rank, is_watched, added_at) \
         VALUES \
         (42, 'ep-other', 'tmdb', 'episode', 'Other List Ep', 'show-1', 'A Show', 1, '1', '2020-01-01', NULL, 1, '2020-01-02 12:31:00'), \
         (42, 'comic-1', 'comicvine', 'comic', 'Issue #1', 'vol-77', 'Saga', NULL, '1', '2012-03-14', NULL, 1, '2020-01-02 12:32:00'), \
         (42, 'comic-2', 'comicvine', 'comic', 'Issue #2', 'vol-77', 'Saga', NULL, '2', '2012-04-11', NULL, 0, '2020-01-02 12:33:00'), \
         (42, 'custom-ep-1', 'custom', 'episode', 'Prologue', ?, 'Café Chronicles', NULL, 'Ep 1', '2024-01-01', NULL, 0, '2020-01-02 12:34:00'), \
         (42, 'custom-ep-2', 'custom', 'episode', 'Epilogue', ?, 'Café Chronicles', NULL, 'Ep 2', '2024-01-08', NULL, 1, '2020-01-02 12:35:00')",
        vec![custom_parent.into(), custom_parent.into()],
    )
    .await;

    assert_eq!(
        lists.parent_removal_preview(41, "show-1").await.unwrap(),
        Some(ParentRemovalPreview {
            count: 2,
            watched_count: 1,
        })
    );
    assert_eq!(
        lists.parent_removal_preview(42, "vol-77").await.unwrap(),
        Some(ParentRemovalPreview {
            count: 2,
            watched_count: 1,
        })
    );
    assert_eq!(
        lists
            .parent_removal_preview(42, custom_parent)
            .await
            .unwrap(),
        Some(ParentRemovalPreview {
            count: 2,
            watched_count: 1,
        })
    );

    assert_eq!(
        lists.remove_parent(41, "show-1").await.unwrap(),
        RemovalResult { removed_count: 2 }
    );
    assert_eq!(
        lists.remove_parent(41, "show-1").await.unwrap(),
        RemovalResult { removed_count: 0 }
    );
    // Watchlist 42's show-1 item remains untouched.
    assert_eq!(
        lists.parent_removal_preview(42, "show-1").await.unwrap(),
        Some(ParentRemovalPreview {
            count: 1,
            watched_count: 1,
        })
    );

    assert_eq!(
        lists.remove_parent(42, "vol-77").await.unwrap(),
        RemovalResult { removed_count: 2 }
    );
    assert_eq!(
        lists.remove_parent(42, custom_parent).await.unwrap(),
        RemovalResult { removed_count: 2 }
    );

    let detail_42 = lists.detail(42).await.unwrap().unwrap();
    assert_eq!(detail_42.items.len(), 1);
    assert_eq!(detail_42.items[0].title, "Other List Ep");
}

#[tokio::test]
async fn mcp_remove_tools_preserve_batch_order_and_isolate_malformed_entries() {
    let fixture = Fixture::v1();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);
    let session = initialize_mcp(&app).await;

    let item_response = call_mcp(
        &app,
        &session,
        "remove_watchlist_items",
        json!({
            "removals": [
                { "watchlistId": 41.0, "watchlistItemId": 102 },
                { "watchlistId": 41, "watchlistItemId": 102 },
                { "watchlistId": 41.5, "watchlistItemId": "bad" },
                null,
                { "watchlistId": 41 }
            ]
        }),
    )
    .await;
    assert_eq!(
        item_response["result"]["structuredContent"],
        json!({
            "results": [
                {
                    "index": 0,
                    "success": true,
                    "code": "removed",
                    "message": "Removed item from watchlist.",
                    "watchlistId": 41,
                    "watchlistItemId": 102,
                    "affectedCount": 1
                },
                {
                    "index": 1,
                    "success": true,
                    "code": "removed",
                    "message": "Removed item from watchlist.",
                    "watchlistId": 41,
                    "watchlistItemId": 102,
                    "affectedCount": 0
                },
                {
                    "index": 2,
                    "success": false,
                    "code": "validation_error",
                    "message": "watchlistId and watchlistItemId are required.",
                    "watchlistId": 41.5,
                    "affectedCount": 0
                },
                {
                    "index": 3,
                    "success": false,
                    "code": "internal_error",
                    "message": "The operation failed unexpectedly. Verify its state before retrying."
                },
                {
                    "index": 4,
                    "success": false,
                    "code": "validation_error",
                    "message": "watchlistId and watchlistItemId are required.",
                    "watchlistId": 41,
                    "affectedCount": 0
                }
            ]
        })
    );

    let parent_response = call_mcp(
        &app,
        &session,
        "remove_watchlist_parents",
        json!({
            "removals": [
                { "watchlistId": 41, "parentId": "show-1" },
                { "watchlistId": 41, "parentId": "" },
                { "watchlistId": 41, "parentId": 99 },
                null
            ]
        }),
    )
    .await;
    assert_eq!(
        parent_response["result"]["structuredContent"],
        json!({
            "results": [
                {
                    "index": 0,
                    "success": true,
                    "code": "removed",
                    "message": "Removed 1 items from watchlist.",
                    "watchlistId": 41,
                    "parentId": "show-1",
                    "affectedCount": 1
                },
                {
                    "index": 1,
                    "success": true,
                    "code": "removed",
                    "message": "Removed 0 items from watchlist.",
                    "watchlistId": 41,
                    "parentId": "",
                    "affectedCount": 0
                },
                {
                    "index": 2,
                    "success": false,
                    "code": "validation_error",
                    "message": "watchlistId and parentId are required.",
                    "watchlistId": 41,
                    "affectedCount": 0
                },
                {
                    "index": 3,
                    "success": false,
                    "code": "internal_error",
                    "message": "The operation failed unexpectedly. Verify its state before retrying."
                }
            ]
        })
    );

    let empty_items = call_mcp(
        &app,
        &session,
        "remove_watchlist_items",
        json!({ "removals": [] }),
    )
    .await;
    assert_eq!(empty_items["result"]["isError"], json!(true));
}
