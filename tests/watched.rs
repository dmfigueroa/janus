use axum::{body::Body, http::Request};
use http_body_util::BodyExt;
use janus_v2::{SetWatched, SetWatchedOutcome, Watchlists};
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
            "janus-v2-watched-{}-{}.db",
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

const ORIGINAL_RECENCY: &str = "2024-01-10 00:00:00";
const ORIGINAL_UPDATED: &str = "2024-01-09 00:00:00";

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

async fn seed_item(lists: &Watchlists, item_id: i64, watched: bool) {
    execute(
        lists,
        "UPDATE watchlist_items SET is_watched=? WHERE id=?",
        vec![i64::from(watched).into(), item_id.into()],
    )
    .await;
    execute(
        lists,
        "UPDATE watchlists SET last_watched_at=?, updated_at=? WHERE id=41",
        vec![ORIGINAL_RECENCY.into(), ORIGINAL_UPDATED.into()],
    )
    .await;
}

fn command(
    item_id: i64,
    is_watched: bool,
    update_watchlist_recency: bool,
    expect_watchlist_id: Option<i64>,
) -> SetWatched {
    SetWatched {
        item_id,
        is_watched,
        update_watchlist_recency,
        expect_watchlist_id,
    }
}

async fn is_watched(lists: &Watchlists, item_id: i64) -> bool {
    lists.item(41, item_id).await.unwrap().unwrap().is_watched
}

async fn last_watched_at(lists: &Watchlists) -> Option<String> {
    lists.record(41).await.unwrap().unwrap().last_watched_at
}

async fn updated_at(lists: &Watchlists) -> Option<String> {
    lists.record(41).await.unwrap().unwrap().updated_at
}

#[tokio::test]
async fn set_watched_fixture_baseline_stats() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    let before = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(before.watchlist.stats.watched_items, 1);
    assert_eq!(before.watchlist.stats.total_items, 3);
}

#[tokio::test]
async fn set_watched_marks_remaining_items_and_recomputes_progress() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;

    let first = lists
        .set_watched(command(101, true, true, Some(41)))
        .await
        .unwrap();
    assert_eq!(first, SetWatchedOutcome::Updated { watchlist_id: 41 });
    let second = lists
        .set_watched(command(103, true, true, Some(41)))
        .await
        .unwrap();
    assert_eq!(second, SetWatchedOutcome::Updated { watchlist_id: 41 });

    let detail = lists.detail(41).await.unwrap().unwrap();
    assert!(detail.items.iter().all(|item| item.is_watched));
    assert_eq!(detail.watchlist.stats.total_items, 3);
    assert_eq!(detail.watchlist.stats.watched_items, 3);
    assert_eq!(detail.watchlist.stats.progress, 100);
    assert!(detail.watchlist.stats.next_unwatched.is_none());
}

#[tokio::test]
async fn set_watched_changes_recency_only_on_a_rising_edge_when_requested() {
    let cases = [
        (false, true, true, true),
        (true, true, true, false),
        (true, false, true, false),
        (false, false, true, false),
        (false, true, false, false),
    ];
    for (stored, target, recency, changes_recency) in cases {
        let fixture = Fixture::v1();
        let lists = lists(&fixture).await;
        seed_item(&lists, 101, stored).await;

        let outcome = lists
            .set_watched(command(101, target, recency, None))
            .await
            .unwrap();
        let changed = stored != target;
        assert_eq!(
            outcome,
            if changed {
                SetWatchedOutcome::Updated { watchlist_id: 41 }
            } else {
                SetWatchedOutcome::Unchanged { watchlist_id: 41 }
            },
            "stored {stored} target {target} recency {recency}"
        );
        assert_eq!(
            is_watched(&lists, 101).await,
            target,
            "stored {stored} target {target} recency {recency}"
        );
        let persisted = last_watched_at(&lists).await;
        let stamp = updated_at(&lists).await;
        if changes_recency {
            assert_ne!(
                persisted.as_deref(),
                Some(ORIGINAL_RECENCY),
                "stored {stored} target {target} recency {recency}"
            );
            assert_ne!(
                stamp.as_deref(),
                Some(ORIGINAL_UPDATED),
                "stored {stored} target {target} recency {recency}"
            );
        } else {
            assert_eq!(
                persisted.as_deref(),
                Some(ORIGINAL_RECENCY),
                "stored {stored} target {target} recency {recency}"
            );
            assert_eq!(
                stamp.as_deref(),
                Some(ORIGINAL_UPDATED),
                "stored {stored} target {target} recency {recency}"
            );
        }
    }
}

#[tokio::test]
async fn set_watched_returns_not_found_for_a_missing_item() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    let before = last_watched_at(&lists).await;
    let outcome = lists
        .set_watched(command(999_999, true, true, None))
        .await
        .unwrap();
    assert_eq!(outcome, SetWatchedOutcome::NotFound);
    assert!(!is_watched(&lists, 101).await);
    assert_eq!(last_watched_at(&lists).await, before);
}

#[tokio::test]
async fn set_watched_returns_not_found_when_the_item_belongs_to_another_watchlist() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_item(&lists, 101, false).await;
    let outcome = lists
        .set_watched(command(101, true, true, Some(42)))
        .await
        .unwrap();
    assert_eq!(outcome, SetWatchedOutcome::NotFound);
    assert!(!is_watched(&lists, 101).await);
    assert_eq!(
        last_watched_at(&lists).await.as_deref(),
        Some(ORIGINAL_RECENCY)
    );
}

#[tokio::test]
async fn set_watched_rolls_back_the_item_when_the_recency_write_aborts() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_item(&lists, 101, false).await;
    execute(
        &lists,
        "CREATE TRIGGER reject_watched_recency BEFORE UPDATE OF last_watched_at ON watchlists \
         BEGIN SELECT RAISE(ABORT, 'recency rejected'); END",
        Vec::new(),
    )
    .await;

    let error = lists
        .set_watched(command(101, true, true, None))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("recency rejected"), "{error}");
    assert!(!is_watched(&lists, 101).await);
    assert_eq!(
        last_watched_at(&lists).await.as_deref(),
        Some(ORIGINAL_RECENCY)
    );
}

#[tokio::test]
async fn set_watched_keeps_last_watched_at_strictly_increasing_across_rising_edges() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_item(&lists, 101, false).await;
    seed_item(&lists, 103, false).await;

    assert_eq!(
        lists
            .set_watched(command(101, true, true, None))
            .await
            .unwrap(),
        SetWatchedOutcome::Updated { watchlist_id: 41 }
    );
    let first = last_watched_at(&lists).await.expect("first rising edge");
    assert_ne!(first, ORIGINAL_RECENCY);

    assert_eq!(
        lists
            .set_watched(command(103, true, true, None))
            .await
            .unwrap(),
        SetWatchedOutcome::Updated { watchlist_id: 41 }
    );
    let second = last_watched_at(&lists).await.expect("second rising edge");
    assert!(second > first, "first {first} second {second}");

    assert_eq!(
        lists
            .set_watched(command(101, true, true, None))
            .await
            .unwrap(),
        SetWatchedOutcome::Unchanged { watchlist_id: 41 }
    );
    assert_eq!(
        last_watched_at(&lists).await.as_deref(),
        Some(second.as_str())
    );
    assert!(is_watched(&lists, 101).await);
    assert!(is_watched(&lists, 103).await);
}

async fn rpc(app: &axum::Router, message: Json, session: Option<&str>) -> axum::response::Response {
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

async fn mcp_result(response: axum::response::Response) -> Json {
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice::<Json>(&bytes).unwrap()["result"].clone()
}

async fn mcp_session(app: &axum::Router) -> String {
    let initialized = rpc(
        app,
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"watched-test","version":"1"}}}),
        None,
    )
    .await;
    let session = initialized.headers()["mcp-session-id"]
        .to_str()
        .unwrap()
        .to_owned();
    let _ = mcp_result(initialized).await;
    session
}

async fn call_watched(app: &axum::Router, session: &str, id: i64, arguments: Json) -> Json {
    mcp_result(
        rpc(
            app,
            json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"set_watchlist_items_watched","arguments":arguments}}),
            Some(session),
        )
        .await,
    )
    .await
}

#[tokio::test]
async fn mcp_set_watched_tool_schema() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    let app = janus_v2::database_router(lists.0.clone());
    let session = mcp_session(&app).await;
    let tools = mcp_result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            Some(&session),
        )
        .await,
    )
    .await;
    let tool = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "set_watchlist_items_watched")
        .unwrap();
    assert_eq!(tool["annotations"]["readOnlyHint"], false);
    assert_eq!(tool["annotations"]["destructiveHint"], false);
    assert_eq!(tool["annotations"]["idempotentHint"], false);
    assert_eq!(
        tool["inputSchema"]["properties"]["updates"]["type"],
        "array"
    );
    assert_eq!(tool["inputSchema"]["properties"]["updates"]["minItems"], 1);
}

#[tokio::test]
async fn mcp_sets_explicit_watched_state_through_an_ordered_batch() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_item(&lists, 101, false).await;
    let app = janus_v2::database_router(lists.0.clone());
    let session = mcp_session(&app).await;
    let called = call_watched(
        &app,
        &session,
        3,
        json!({"updates":[
            {"watchlistItemId":101,"isWatched":true},
            {"watchlistItemId":101,"isWatched":false}
        ]}),
    )
    .await;
    assert_ne!(called.get("isError"), Some(&json!(true)));
    let results = called["structuredContent"]["results"].as_array().unwrap();
    assert_eq!(results[0]["index"], 0);
    assert_eq!(results[0]["success"], true);
    assert_eq!(results[0]["code"], "watched_updated");
    assert_eq!(
        results[0]["message"],
        "Watchlist item watched state updated."
    );
    assert_eq!(results[0]["watchlistItemId"], 101);
    assert_eq!(results[1]["index"], 1);
    assert_eq!(results[1]["code"], "watched_updated");
    assert_eq!(results[1]["watchlistItemId"], 101);
    assert!(!is_watched(&lists, 101).await);
    assert_ne!(
        last_watched_at(&lists).await.as_deref(),
        Some(ORIGINAL_RECENCY)
    );
}

#[tokio::test]
async fn mcp_rejects_a_watched_update_without_an_explicit_flag() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_item(&lists, 101, false).await;
    let app = janus_v2::database_router(lists.0.clone());
    let session = mcp_session(&app).await;
    let called = call_watched(
        &app,
        &session,
        2,
        json!({"updates":[{"watchlistItemId":101}]}),
    )
    .await;
    assert_ne!(called.get("isError"), Some(&json!(true)));
    assert_eq!(
        called["structuredContent"]["results"][0],
        json!({
            "index": 0,
            "success": false,
            "code": "validation_error",
            "message": "watchlistItemId and isWatched are required.",
            "watchlistItemId": 101
        })
    );
    assert!(!is_watched(&lists, 101).await);
    assert_eq!(
        last_watched_at(&lists).await.as_deref(),
        Some(ORIGINAL_RECENCY)
    );
}

#[tokio::test]
async fn mcp_returns_ordered_not_found_results_for_missing_items() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    let app = janus_v2::database_router(lists.0.clone());
    let session = mcp_session(&app).await;
    let called = call_watched(
        &app,
        &session,
        2,
        json!({"updates":[
            {"watchlistItemId":999999,"isWatched":true},
            {"watchlistItemId":999998,"isWatched":false}
        ]}),
    )
    .await;
    assert_ne!(called.get("isError"), Some(&json!(true)));
    assert_eq!(
        called["structuredContent"]["results"],
        json!([
            {
                "index": 0,
                "success": false,
                "code": "not_found",
                "message": "Item not found.",
                "watchlistItemId": 999999
            },
            {
                "index": 1,
                "success": false,
                "code": "not_found",
                "message": "Item not found.",
                "watchlistItemId": 999998
            }
        ])
    );
}

#[tokio::test]
async fn mcp_quiet_watch_skips_recency() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_item(&lists, 103, false).await;
    let app = janus_v2::database_router(lists.0.clone());
    let session = mcp_session(&app).await;
    let called = call_watched(
        &app,
        &session,
        2,
        json!({"updates":[
            {"watchlistItemId":103,"isWatched":true,"updateWatchlistRecency":false}
        ]}),
    )
    .await;
    assert_ne!(called.get("isError"), Some(&json!(true)));
    let results = &called["structuredContent"]["results"];
    assert_eq!(results[0]["code"], "watched_updated");
    assert_eq!(results[0]["success"], true);
    assert!(is_watched(&lists, 103).await);
    assert_eq!(
        last_watched_at(&lists).await.as_deref(),
        Some(ORIGINAL_RECENCY)
    );
}

#[tokio::test]
async fn mcp_batch_continues_after_not_found() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_item(&lists, 101, false).await;
    seed_item(&lists, 103, false).await;
    let app = janus_v2::database_router(lists.0.clone());
    let session = mcp_session(&app).await;
    let called = call_watched(
        &app,
        &session,
        2,
        json!({"updates":[
            {"watchlistItemId":999999,"isWatched":true},
            {"watchlistItemId":103,"isWatched":true,"updateWatchlistRecency":false}
        ]}),
    )
    .await;
    assert_ne!(called.get("isError"), Some(&json!(true)));
    let results = &called["structuredContent"]["results"];
    assert_eq!(results[0]["code"], "not_found");
    assert_eq!(results[1]["code"], "watched_updated");
    assert_eq!(results[1]["success"], true);
    assert!(is_watched(&lists, 103).await);
    assert!(!is_watched(&lists, 101).await);
}

#[tokio::test]
async fn mcp_rejects_a_wrong_watched_flag_type_before_any_entry_runs() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_item(&lists, 101, false).await;
    let app = janus_v2::database_router(lists.0.clone());
    let session = mcp_session(&app).await;
    let called = call_watched(
        &app,
        &session,
        2,
        json!({"updates":[
            {"watchlistItemId":101,"isWatched":true},
            {"watchlistItemId":103,"isWatched":"yes"}
        ]}),
    )
    .await;
    assert_eq!(called["isError"], true);
    assert!(!is_watched(&lists, 101).await);
    assert_eq!(
        last_watched_at(&lists).await.as_deref(),
        Some(ORIGINAL_RECENCY)
    );
}

async fn response_text(response: axum::response::Response) -> String {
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

fn post(uri: &str, content_type: &str, htmx: bool, body: String) -> Request<Body> {
    let mut request = Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", content_type);
    if htmx {
        request = request.header("hx-request", "true");
    }
    request.body(Body::from(body)).unwrap()
}

#[tokio::test]
async fn detail_page_renders_watch_controls() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    let app = janus_v2::database_router(lists.0.clone());
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41?unwatched=false")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let html = response_text(response).await;
    assert!(html.contains("id=\"watchlist-progress\""), "{html}");
    assert!(html.contains("type=\"module\""), "{html}");
    assert!(!html.contains("watched.js"), "{html}");
    assert!(
        html.contains(
            "hx-disabled-elt=\".timeline .item-status, .timeline .item-quiet-watch, .queue-watch\""
        ),
        "{html}"
    );
    assert!(
        html.contains("aria-label=\"Mark Opening &#60;script&#62; watched\""),
        "{html}"
    );
    assert!(
        html.contains("aria-label=\"Mark Second unwatched\""),
        "{html}"
    );
    assert!(html.contains("aria-pressed=\"true\""), "{html}");
    assert!(
        html.contains("/watchlists/41/items/101/menu?query=&amp;unwatched=false"),
        "{html}"
    );
    assert!(
        !html.contains("Mark watched without updating list"),
        "{html}"
    );
    assert!(html.contains("id=\"reorder-recovery\""), "{html}");

    let unwatched_menu = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/items/101/menu?query=opening&unwatched=false")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unwatched_menu.status(), axum::http::StatusCode::OK);
    let unwatched_menu_html = response_text(unwatched_menu).await;
    assert!(
        unwatched_menu_html.contains("Mark watched without updating list"),
        "{unwatched_menu_html}"
    );
    assert!(
        unwatched_menu_html
            .contains("/watchlists/41/items/101/watched?query=opening&amp;unwatched=false"),
        "{unwatched_menu_html}"
    );

    let watched_menu = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/items/102/menu?unwatched=false")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(watched_menu.status(), axum::http::StatusCode::OK);
    let watched_menu_html = response_text(watched_menu).await;
    assert!(
        !watched_menu_html.contains("Mark watched without updating list"),
        "{watched_menu_html}"
    );

    let missing_menu = app
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/items/999/menu")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_menu.status(), axum::http::StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn detail_page_shares_a_timeline_queue() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    let app = janus_v2::database_router(lists.0.clone());
    let response = app
        .oneshot(
            Request::builder()
                .uri("/watchlists/41?unwatched=false")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let html = response_text(response).await;
    assert!(html.contains("hx-sync=\"this:queue\""), "{html}");
    assert!(html.contains("hx-sync=\".timeline:queue\""), "{html}");
    assert!(
        html.contains("hx-sync=\"closest .timeline:queue\""),
        "{html}"
    );
}

#[tokio::test]
async fn htmx_watch_returns_the_timeline_fragment() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    let app = janus_v2::database_router(lists.0.clone());
    let response = app
        .oneshot(post(
            "/watchlists/41/items/101/watched?unwatched=false",
            "application/x-www-form-urlencoded",
            true,
            "isWatched=true&updateWatchlistRecency=true".into(),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    assert!(
        response.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    assert_eq!(response.headers()["vary"], "HX-Request, Accept");
    let html = response_text(response).await;
    assert!(!html.contains("<!doctype"), "{html}");
    assert!(html.contains("aria-pressed=\"true\""), "{html}");
    assert!(html.contains("class=\"is-watched\""), "{html}");
    assert!(is_watched(&lists, 101).await);
}

#[tokio::test]
async fn htmx_watch_returns_out_of_band_progress() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    let app = janus_v2::database_router(lists.0.clone());
    let response = app
        .oneshot(post(
            "/watchlists/41/items/101/watched?unwatched=false",
            "application/x-www-form-urlencoded",
            true,
            "isWatched=true&updateWatchlistRecency=true".into(),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let html = response_text(response).await;
    assert!(html.contains("hx-swap-oob=\"outerHTML\""), "{html}");
    assert!(html.contains("id=\"watchlist-progress\""), "{html}");
    assert!(html.contains("2/3 Watched"), "{html}");
    assert!(html.contains("67% Complete"), "{html}");
}

#[tokio::test]
async fn json_watch_reports_watched_updated_for_a_change() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_item(&lists, 101, false).await;
    let app = janus_v2::database_router(lists.0.clone());
    let response = app
        .oneshot(post(
            "/watchlists/41/items/101/watched",
            "application/json",
            false,
            json!({"isWatched": true}).to_string(),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let body: Json = serde_json::from_str(&response_text(response).await).unwrap();
    assert_eq!(
        body,
        json!({
            "success": true,
            "code": "watched_updated",
            "message": "Watchlist item watched state updated.",
            "watchlistId": 41,
            "watchlistItemId": 101
        })
    );
    assert_ne!(
        last_watched_at(&lists).await.as_deref(),
        Some(ORIGINAL_RECENCY)
    );
    assert!(is_watched(&lists, 101).await);
}

#[tokio::test]
async fn json_watch_repeat_keeps_recency() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_item(&lists, 101, false).await;
    let app = janus_v2::database_router(lists.0.clone());
    let first = app
        .clone()
        .oneshot(post(
            "/watchlists/41/items/101/watched",
            "application/json",
            false,
            json!({"isWatched": true}).to_string(),
        ))
        .await
        .unwrap();
    assert_eq!(first.status(), axum::http::StatusCode::OK);
    let recency = last_watched_at(&lists).await;
    assert_ne!(recency.as_deref(), Some(ORIGINAL_RECENCY));

    let second = app
        .oneshot(post(
            "/watchlists/41/items/101/watched",
            "application/json",
            false,
            json!({"isWatched": true}).to_string(),
        ))
        .await
        .unwrap();
    assert_eq!(second.status(), axum::http::StatusCode::OK);
    let second_body: Json = serde_json::from_str(&response_text(second).await).unwrap();
    assert_eq!(second_body["code"], "watched_updated");
    assert_eq!(second_body["success"], true);
    assert_eq!(last_watched_at(&lists).await, recency);
    assert!(is_watched(&lists, 101).await);
}

#[tokio::test]
async fn htmx_quiet_watch_keeps_recency() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_item(&lists, 103, false).await;
    let app = janus_v2::database_router(lists.0.clone());
    let quiet = app
        .oneshot(post(
            "/watchlists/41/items/103/watched?unwatched=false",
            "application/x-www-form-urlencoded",
            true,
            "isWatched=true&updateWatchlistRecency=false".into(),
        ))
        .await
        .unwrap();
    assert_eq!(quiet.status(), axum::http::StatusCode::OK);
    assert!(is_watched(&lists, 103).await);
    assert_eq!(
        last_watched_at(&lists).await.as_deref(),
        Some(ORIGINAL_RECENCY)
    );
}

#[tokio::test]
async fn json_watch_foreign_item_is_not_found() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    let app = janus_v2::database_router(lists.0.clone());
    let foreign = app
        .oneshot(post(
            "/watchlists/42/items/101/watched",
            "application/json",
            false,
            json!({"isWatched": true}).to_string(),
        ))
        .await
        .unwrap();
    assert_eq!(foreign.status(), axum::http::StatusCode::NOT_FOUND);
    let body: Json = serde_json::from_str(&response_text(foreign).await).unwrap();
    assert_eq!(body["code"], "not_found");
    assert_eq!(body["message"], "Item not found.");
    assert!(!is_watched(&lists, 101).await);
}

#[tokio::test]
async fn json_watch_missing_item_is_not_found() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    let missing = janus_v2::database_router(lists.0.clone())
        .oneshot(post(
            "/watchlists/41/items/999999/watched",
            "application/json",
            false,
            json!({"isWatched": false}).to_string(),
        ))
        .await
        .unwrap();
    assert_eq!(missing.status(), axum::http::StatusCode::NOT_FOUND);
    let missing_body: Json = serde_json::from_str(&response_text(missing).await).unwrap();
    assert_eq!(missing_body["code"], "not_found");
    assert_eq!(missing_body["watchlistItemId"], 999999);
}
