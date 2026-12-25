use crate::common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{mcp_session, result, rpc, schema_snapshot, seeded_memory_db};
use janus_v2::{DeleteOutcome, LineupReference, Watchlists, create_custom_lineup, set_lineup_watchlists};
use sea_orm::{ConnectionTrait, DbBackend, Statement, Value};
use serde_json::json;
use tower::ServiceExt;

async fn open() -> Watchlists {
    Watchlists(seeded_memory_db().await)
}

async fn count(lists: &Watchlists, sql: &str, id: i64) -> i64 {
    lists
        .0
        .query_one_raw(Statement::from_sql_and_values(DbBackend::Sqlite, sql, vec![Value::from(id)]))
        .await
        .unwrap()
        .unwrap()
        .try_get_by_index(0)
        .unwrap()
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
    let mut request =
        Request::builder().method(method).uri(uri).header("content-type", content_type).header("accept", accept);
    if htmx {
        request = request.header("hx-request", "true");
    }
    app.clone().oneshot(request.body(Body::from(payload)).unwrap()).await.unwrap()
}

#[tokio::test]
async fn delete_watchlist_cascades_items_and_lineup_memberships_and_leaves_other_lists() {
    let lists = open().await;
    let before_schema = schema_snapshot(&lists.0).await;
    lists
        .0
        .execute_raw(Statement::from_string(
            DbBackend::Sqlite,
            "INSERT INTO watchlist_items(watchlist_id, tmdb_id, source, media_type, title) VALUES(42, 'keep', 'tmdb', 'movie', 'Keep')".to_owned(),
        ))
        .await
        .unwrap();
    let lineup_id = create_custom_lineup(&lists, "Delete cascade").await.unwrap();
    set_lineup_watchlists(&lists, LineupReference::Custom(lineup_id), &[41, 42]).await.unwrap();

    assert_eq!(lists.delete_watchlist(41).await.unwrap(), DeleteOutcome::Deleted);
    assert_eq!(lists.delete_watchlist(41).await.unwrap(), DeleteOutcome::NotFound);
    assert_eq!(lists.delete_watchlist(999_999).await.unwrap(), DeleteOutcome::NotFound);
    assert_eq!(count(&lists, "SELECT COUNT(*) FROM watchlists WHERE id=?", 41).await, 0);
    assert_eq!(count(&lists, "SELECT COUNT(*) FROM watchlist_items WHERE watchlist_id=?", 41).await, 0);
    assert_eq!(count(&lists, "SELECT COUNT(*) FROM lineup_watchlists WHERE watchlist_id=?", 41).await, 0);
    assert_eq!(count(&lists, "SELECT COUNT(*) FROM watchlist_items WHERE watchlist_id=?", 42).await, 1);
    assert_eq!(count(&lists, "SELECT COUNT(*) FROM lineup_watchlists WHERE watchlist_id=?", 42).await, 1);
    assert_eq!(schema_snapshot(&lists.0).await, before_schema);
}

#[tokio::test]
async fn web_delete_redirects_html_sends_htmx_home_and_returns_json() {
    let lists = open().await;
    let app = janus_v2::database_router(lists.0.clone());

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
    assert!(lists.record(41).await.unwrap().is_none());

    let fresh_app = janus_v2::database_router(seeded_memory_db().await);
    let redirected = send(
        &fresh_app,
        "POST",
        "/watchlists/41/delete",
        "application/x-www-form-urlencoded",
        "text/html",
        true,
        "surface=detail",
    )
    .await;
    assert_eq!(redirected.headers()["hx-redirect"], "/watchlists");

    let json_lists = open().await;
    let json_app = janus_v2::database_router(json_lists.0.clone());
    let json_response = send(
        &json_app,
        "POST",
        "/watchlists/41/delete",
        "application/json",
        "application/json",
        false,
        r#"{"surface":"home"}"#,
    )
    .await;
    assert_eq!(json_response.status(), StatusCode::OK);
    let parsed: serde_json::Value = serde_json::from_str(&common::body(json_response).await).unwrap();
    assert_eq!(parsed["code"], "deleted");
    assert_eq!(count(&json_lists, "SELECT COUNT(*) FROM watchlist_items WHERE watchlist_id=?", 41).await, 0);

    let home = send(
        &json_app,
        "POST",
        "/watchlists/42/delete",
        "application/x-www-form-urlencoded",
        "text/html",
        true,
        "surface=browse",
    )
    .await;
    assert_eq!(home.headers()["hx-reswap"], "none");
    assert!(home.headers()["hx-trigger"].to_str().unwrap().contains("watchlist-deleted"));

    let missing =
        send(&json_app, "POST", "/watchlists/999999/delete", "application/json", "application/json", false, "{}").await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn delete_watchlists_returns_ordered_rows_and_cascades() {
    let lists = open().await;
    let lineup = create_custom_lineup(&lists, "Delete cascade").await.unwrap();
    set_lineup_watchlists(&lists, LineupReference::Custom(lineup), &[41, 42]).await.unwrap();
    let app = janus_v2::database_router(lists.0.clone());
    let session = mcp_session(&app, "delete-batch").await;
    let empty = result(
        rpc(
            &app,
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "delete_watchlists", "arguments": {"watchlistIds": []}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(empty["isError"], true);

    let response = result(
        rpc(
            &app,
            json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "delete_watchlists", "arguments": {"watchlistIds": [41, 999999, 0, "later", 1.5]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let results = response["structuredContent"]["results"].as_array().unwrap();
    assert_eq!(results[0]["code"], "deleted");
    assert_eq!(results[1]["code"], "not_found");
    assert_eq!(results[2]["code"], "validation_error");
    assert_eq!(results[3]["code"], "validation_error");
    assert_eq!(results[4]["code"], "validation_error");
    assert_eq!(count(&lists, "SELECT COUNT(*) FROM lineup_watchlists WHERE watchlist_id=?", 41).await, 0);
    assert_eq!(count(&lists, "SELECT COUNT(*) FROM lineup_watchlists WHERE watchlist_id=?", 42).await, 1);
}

#[tokio::test]
async fn delete_confirmation_patterns_match_literal_names_with_punctuation() {
    let lists = open().await;
    let app = janus_v2::database_router(lists.0.clone());
    for (name, expected_pattern) in [
        ("Sci-Fi", r"\s*Sci-Fi\s*"),
        ("Movies (2026) [a-z] .+?", r"\s*Movies \(2026\) \[a-z\] \.\+\?\s*"),
        (r"Books | Comics {new} \ 🚀", r"\s*Books \| Comics \{new\} \\ 🚀\s*"),
        ("A/B & <C>", r"\s*A/B &#38; &#60;C&#62;\s*"),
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
        let html = common::body(response).await;
        assert!(html.contains(&format!("pattern=\"{expected_pattern}\"")));
    }
}
