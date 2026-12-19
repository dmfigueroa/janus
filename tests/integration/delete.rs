use crate::common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{Fixture, body, mcp_session, result, rpc, schema_snapshot};
use janus_v2::{
    DeleteOutcome, LineupReference, Watchlists, create_custom_lineup, set_lineup_watchlists,
};
use sea_orm::{ConnectionTrait, DbBackend, Statement, Value};
use serde_json::json;
use tower::ServiceExt;

async fn open(fixture: &Fixture) -> Watchlists {
    Watchlists(janus_v2::open_database(&fixture.0).await.unwrap())
}

async fn count(lists: &Watchlists, sql: &str, id: i64) -> i64 {
    lists
        .0
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            sql,
            vec![Value::from(id)],
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get_by_index(0)
        .unwrap()
}

#[tokio::test]
async fn delete_watchlist_removes_the_row_and_reports_a_second_delete_as_missing() {
    let fixture = Fixture::v1().await;
    let lists = open(&fixture).await;
    assert_eq!(
        lists.delete_watchlist(41).await.unwrap(),
        DeleteOutcome::Deleted
    );
    assert!(lists.record(41).await.unwrap().is_none());
    assert_eq!(
        lists.delete_watchlist(41).await.unwrap(),
        DeleteOutcome::NotFound
    );
    assert_eq!(
        lists.delete_watchlist(999_999).await.unwrap(),
        DeleteOutcome::NotFound
    );
}

#[tokio::test]
async fn delete_watchlist_cascades_items_and_lineup_memberships_and_leaves_other_lists() {
    let fixture = Fixture::v1().await;
    let lists = open(&fixture).await;
    let before_schema = schema_snapshot(&lists.0).await;
    lists
        .0
        .execute_raw(Statement::from_string(
            DbBackend::Sqlite,
            "INSERT INTO watchlist_items(watchlist_id, tmdb_id, source, media_type, title) VALUES(42, 'keep', 'tmdb', 'movie', 'Keep')".to_owned(),
        ))
        .await
        .unwrap();
    let kept_items = count(
        &lists,
        "SELECT COUNT(*) FROM watchlist_items WHERE watchlist_id=?",
        42,
    )
    .await;
    assert_eq!(kept_items, 1);
    let doomed_items = count(
        &lists,
        "SELECT COUNT(*) FROM watchlist_items WHERE watchlist_id=?",
        41,
    )
    .await;
    assert!(doomed_items > 0);
    let lineup_id = create_custom_lineup(&lists, "Delete cascade")
        .await
        .unwrap();
    set_lineup_watchlists(&lists, LineupReference::Custom(lineup_id), &[41, 42])
        .await
        .unwrap();
    assert_eq!(
        count(
            &lists,
            "SELECT COUNT(*) FROM lineup_watchlists WHERE watchlist_id=?",
            41,
        )
        .await,
        1
    );

    assert_eq!(
        lists.delete_watchlist(41).await.unwrap(),
        DeleteOutcome::Deleted
    );

    assert_eq!(
        count(&lists, "SELECT COUNT(*) FROM watchlists WHERE id=?", 41).await,
        0
    );
    assert_eq!(
        count(
            &lists,
            "SELECT COUNT(*) FROM watchlist_items WHERE watchlist_id=?",
            41,
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &lists,
            "SELECT COUNT(*) FROM lineup_watchlists WHERE watchlist_id=?",
            41,
        )
        .await,
        0
    );
    assert_eq!(
        count(&lists, "SELECT COUNT(*) FROM watchlists WHERE id=?", 42).await,
        1
    );
    assert_eq!(
        count(
            &lists,
            "SELECT COUNT(*) FROM watchlist_items WHERE watchlist_id=?",
            42,
        )
        .await,
        kept_items
    );
    assert_eq!(
        count(
            &lists,
            "SELECT COUNT(*) FROM lineup_watchlists WHERE watchlist_id=?",
            42,
        )
        .await,
        1
    );
    assert_eq!(
        count(&lists, "SELECT COUNT(*) FROM lineups WHERE id=?", lineup_id).await,
        1
    );
    assert_eq!(schema_snapshot(&lists.0).await, before_schema);
    assert!(fixture.0.is_file());
}

#[tokio::test]
async fn opening_a_missing_database_creates_and_baselines_it() {
    let missing = std::env::temp_dir().join(format!(
        "janus-v2-delete-missing-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    assert!(!missing.exists());
    let database = janus_v2::open_database(&missing).await.unwrap();
    assert!(missing.is_file());
    database.close().await.unwrap();
    let _ = std::fs::remove_file(&missing);
}

async fn router(fixture: &Fixture) -> axum::Router {
    janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap())
}

async fn send(
    app: &axum::Router,
    method: &str,
    uri: &str,
    content_type: &str,
    accept: &str,
    htmx: bool,
    payload: &'static str,
) -> axum::response::Response {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", content_type)
        .header("accept", accept);
    if htmx {
        request = request.header("hx-request", "true");
    }
    app.clone()
        .oneshot(request.body(Body::from(payload)).unwrap())
        .await
        .unwrap()
}

#[tokio::test]
async fn detail_and_home_pages_include_the_delete_dialog() {
    let fixture = Fixture::v1().await;
    let app = router(&fixture).await;
    let detail = body(
        send(
            &app,
            "GET",
            "/watchlists/41",
            "text/html",
            "text/html",
            false,
            "",
        )
        .await,
    )
    .await;
    assert!(detail.contains("data-watchlist-delete-open"));
    assert!(detail.contains("Delete watchlist"));
    assert!(detail.contains("id=\"watchlist-delete-dialog\""));
    assert!(detail.contains("commandfor=\"watchlist-delete-dialog\""));
    assert!(detail.contains("/watchlists/41/delete?surface=detail"));
    let home = body(
        send(
            &app,
            "GET",
            "/watchlists",
            "text/html",
            "text/html",
            false,
            "",
        )
        .await,
    )
    .await;
    assert!(home.contains("/watchlists/41/menu?surface=browse"));
    assert!(home.contains("id=\"watchlist-delete-dialog\""));
    let menu = body(
        send(
            &app,
            "GET",
            "/watchlists/41/menu?surface=browse&menuId=card-menu-41-browse",
            "text/html",
            "text/html",
            true,
            "",
        )
        .await,
    )
    .await;
    assert!(menu.contains("data-watchlist-delete-open"));
    assert!(menu.contains("/delete?surface=browse"));
}

#[tokio::test]
async fn delete_form_describes_the_watchlist_for_html_and_json() {
    let fixture = Fixture::v1().await;
    let app = router(&fixture).await;
    let html = body(
        send(
            &app,
            "GET",
            "/watchlists/41/delete?surface=browse&lineupId=",
            "text/html",
            "text/html",
            true,
            "",
        )
        .await,
    )
    .await;
    assert!(html.contains("Delete watchlist?"));
    assert!(html.contains(
        "This permanently deletes this watchlist and all its items. This cannot be undone."
    ));
    assert!(html.contains("Type the watchlist name to confirm"));
    assert!(html.contains("Copy watchlist name"));
    assert!(html.contains("name=\"surface\" value=\"home\""));
    assert!(html.contains("Café 東京"));
    assert!(html.contains("data-watchlist-delete-submit"));
    assert!(html.contains("disabled"));

    let json_response = send(
        &app,
        "GET",
        "/watchlists/41/delete",
        "text/html",
        "application/json",
        false,
        "",
    )
    .await;
    assert_eq!(json_response.status(), StatusCode::OK);
    let parsed: serde_json::Value = serde_json::from_str(&body(json_response).await).unwrap();
    assert_eq!(parsed["watchlistId"], 41);
    assert_eq!(parsed["name"], "Café 東京 <collection>");
}

#[tokio::test]
async fn web_delete_redirects_html_sends_htmx_home_and_returns_json() {
    let fixture = Fixture::v1().await;
    let app = router(&fixture).await;

    let html = send(
        &app,
        "POST",
        "/watchlists/41/delete",
        "application/x-www-form-urlencoded",
        "text/html",
        false,
        "surface=detail",
    )
    .await;
    assert_eq!(html.status(), StatusCode::SEE_OTHER);
    assert_eq!(html.headers()["location"], "/watchlists");
    assert!(open(&fixture).await.record(41).await.unwrap().is_none());

    let fixture = Fixture::v1().await;
    let app = router(&fixture).await;
    let redirected = send(
        &app,
        "POST",
        "/watchlists/41/delete",
        "application/x-www-form-urlencoded",
        "text/html",
        true,
        "surface=detail",
    )
    .await;
    assert_eq!(redirected.status(), StatusCode::OK);
    assert_eq!(redirected.headers()["hx-redirect"], "/watchlists");

    let fixture = Fixture::v1().await;
    let app = router(&fixture).await;
    let lists = open(&fixture).await;
    let doomed = count(
        &lists,
        "SELECT COUNT(*) FROM watchlist_items WHERE watchlist_id=?",
        41,
    )
    .await;
    assert!(doomed > 0);
    let json_response = send(
        &app,
        "POST",
        "/watchlists/41/delete",
        "application/json",
        "application/json",
        false,
        r#"{"surface":"home"}"#,
    )
    .await;
    assert_eq!(json_response.status(), StatusCode::OK);
    let parsed: serde_json::Value = serde_json::from_str(&body(json_response).await).unwrap();
    assert_eq!(
        parsed,
        json!({
            "success": true,
            "code": "deleted",
            "message": "Watchlist deleted.",
            "watchlistId": 41
        })
    );
    assert_eq!(
        count(
            &lists,
            "SELECT COUNT(*) FROM watchlist_items WHERE watchlist_id=?",
            41,
        )
        .await,
        0
    );
    assert!(lists.record(42).await.unwrap().is_some());

    let home = send(
        &app,
        "POST",
        "/watchlists/42/delete",
        "application/x-www-form-urlencoded",
        "text/html",
        true,
        "surface=browse",
    )
    .await;
    assert_eq!(home.status(), StatusCode::OK);
    assert_eq!(home.headers()["hx-reswap"], "none");
    let trigger = home.headers()["hx-trigger"].to_str().unwrap().to_owned();
    assert!(trigger.contains("watchlist-deleted"));
    assert!(trigger.contains("watchlist-saved"));
    assert!(trigger.contains("Watchlist deleted"));
    assert!(body(home).await.contains("Watchlist deleted"));

    let watch_now = send(
        &app,
        "POST",
        "/watchlists/999999/delete",
        "application/x-www-form-urlencoded",
        "text/html",
        true,
        "surface=watch-now",
    )
    .await;
    assert_eq!(watch_now.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        watch_now.headers()["x-janus-message"],
        "Watchlist not found."
    );
    assert!(body(watch_now).await.contains("Watchlist not found."));

    let missing = send(
        &app,
        "POST",
        "/watchlists/999999/delete",
        "application/json",
        "application/json",
        false,
        "{}",
    )
    .await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    let parsed: serde_json::Value = serde_json::from_str(&body(missing).await).unwrap();
    assert_eq!(
        parsed,
        json!({
            "success": false,
            "code": "not_found",
            "message": "Watchlist not found."
        })
    );
}

#[tokio::test]
async fn delete_watchlists_returns_ordered_rows_and_cascades() {
    let fixture = Fixture::v1().await;
    let lists = open(&fixture).await;
    let lineup = create_custom_lineup(&lists, "Delete cascade")
        .await
        .unwrap();
    set_lineup_watchlists(&lists, LineupReference::Custom(lineup), &[41, 42])
        .await
        .unwrap();
    let app = janus_v2::database_router(lists.0.clone());
    let session = mcp_session(&app, "delete-batch").await;
    let empty = result(
        rpc(
            &app,
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {"name": "delete_watchlists", "arguments": {"watchlistIds": []}}
            }),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(empty["isError"], true);
    assert_eq!(
        empty["content"][0]["text"],
        "watchlistIds must be a non-empty array"
    );

    let doomed = count(
        &lists,
        "SELECT COUNT(*) FROM watchlist_items WHERE watchlist_id=?",
        41,
    )
    .await;
    assert!(doomed > 0);
    let response = result(
        rpc(
            &app,
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "delete_watchlists",
                    "arguments": {"watchlistIds": [41, 999999, 0, "later", 1.5]}
                }
            }),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(
        response["structuredContent"]["results"],
        json!([
            {
                "index": 0,
                "success": true,
                "code": "deleted",
                "message": "Watchlist deleted.",
                "watchlistId": 41
            },
            {
                "index": 1,
                "success": false,
                "code": "not_found",
                "message": "Watchlist not found.",
                "watchlistId": 999999
            },
            {
                "index": 2,
                "success": false,
                "code": "validation_error",
                "message": "Number must be greater than 0",
                "watchlistId": 0
            },
            {
                "index": 3,
                "success": false,
                "code": "validation_error",
                "message": "Expected number, received string"
            },
            {
                "index": 4,
                "success": false,
                "code": "validation_error",
                "message": "Expected integer, received float",
                "watchlistId": 1.5
            }
        ])
    );
    assert_eq!(
        count(
            &lists,
            "SELECT COUNT(*) FROM watchlist_items WHERE watchlist_id=?",
            41,
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &lists,
            "SELECT COUNT(*) FROM lineup_watchlists WHERE watchlist_id=?",
            41,
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &lists,
            "SELECT COUNT(*) FROM lineup_watchlists WHERE watchlist_id=?",
            42,
        )
        .await,
        1
    );
    assert!(lists.record(42).await.unwrap().is_some());
}

#[tokio::test]
async fn delete_confirmation_patterns_match_literal_names_with_punctuation() {
    let fixture = Fixture::v1().await;
    let lists = open(&fixture).await;
    let app = janus_v2::database_router(lists.0.clone());
    for name in [
        "Sci-Fi",
        "Movies (2026) [a-z] .+?",
        "Books | Comics {new} \\ 🚀",
        "A/B & <C>",
    ] {
        lists
            .0
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Sqlite,
                "UPDATE watchlists SET name=? WHERE id=41",
                vec![name.into()],
            ))
            .await
            .unwrap();
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/watchlists/41/delete")
                    .header("accept", "text/html")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let html = body(response).await;
        let output =
            std::process::Command::new(std::env::var("JANUS_TEST_NODE").unwrap_or("node".into()))
                .args([
                    "-e",
                    r#"
                const assert = require('node:assert/strict');
                const { JSDOM } = require('jsdom');
                const document = new JSDOM(process.argv[1]).window.document;
                const pattern = document.querySelector('#watchlist-delete-confirm').pattern;
                const expression = new RegExp('^(?:' + pattern + ')$', 'v');
                assert.ok(expression.test(process.argv[2]));
                assert.ok(expression.test('  ' + process.argv[2] + '  '));
                assert.ok(!expression.test('wrong name'));
            "#,
                ])
                .arg(html)
                .arg(name)
                .output()
                .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
