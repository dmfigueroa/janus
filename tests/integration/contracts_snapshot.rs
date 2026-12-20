//! Subcutaneous (`Router::oneshot`) + `insta` snapshot contracts for Askama HTML/HTMX
//! fragments and MCP envelopes.
//!
//! These tests exercise the real Axum router, Askama templates, HTMX headers, and
//! rmcp tool handlers against an in-memory SQLite Fresh Fixture without a browser.

use crate::common::{body, mcp_session, result, rpc, seeded_memory_db, set_release_mode};
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{Value, json};
use tower::ServiceExt;

fn html_filters() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            r"/static/[a-zA-Z0-9._-]+?\.[0-9a-f]{8,}\.(css|js|svg|png|ico)",
            "/static/[hashed-asset].$1",
        ),
        (
            r"\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}:\d{2}(?:\.\d+)?Z?",
            "[timestamp]",
        ),
        (
            r"custom-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}",
            "custom-[uuid]",
        ),
    ]
}

async fn htmx_get(app: &axum::Router, uri: &str) -> String {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(uri)
                .header("hx-request", "true")
                .header("accept", "text/html")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK, "GET {uri}");
    body(response).await
}

#[tokio::test]
async fn htmx_browse_home_fragment() {
    let app = janus_v2::database_router(seeded_memory_db().await);
    let html = htmx_get(&app, "/watchlists").await;
    insta::with_settings!({ filters => html_filters() }, {
        insta::assert_snapshot!("htmx_browse_home_fragment", html);
    });
}

#[tokio::test]
async fn htmx_watchlist_detail_custom_timeline() {
    let app = janus_v2::database_router(seeded_memory_db().await);
    let html = htmx_get(&app, "/watchlists/41").await;
    insta::with_settings!({ filters => html_filters() }, {
        insta::assert_snapshot!("htmx_watchlist_detail_custom_timeline", html);
    });
}

#[tokio::test]
async fn htmx_watchlist_detail_release_timeline() {
    let database = seeded_memory_db().await;
    set_release_mode(&database, 41, false).await;
    let app = janus_v2::database_router(database);
    let html = htmx_get(&app, "/watchlists/41?unwatched=false").await;
    insta::with_settings!({ filters => html_filters() }, {
        insta::assert_snapshot!("htmx_watchlist_detail_release_timeline", html);
    });
}

#[tokio::test]
async fn htmx_edit_item_dialog_fragment() {
    let app = janus_v2::database_router(seeded_memory_db().await);
    let html = htmx_get(&app, "/watchlists/41/items/102/edit").await;
    insta::with_settings!({ filters => html_filters() }, {
        insta::assert_snapshot!("htmx_edit_item_dialog_fragment", html);
    });
}

#[tokio::test]
async fn htmx_delete_watchlist_dialog_fragment() {
    let app = janus_v2::database_router(seeded_memory_db().await);
    let html = htmx_get(&app, "/watchlists/41/delete").await;
    insta::with_settings!({ filters => html_filters() }, {
        insta::assert_snapshot!("htmx_delete_watchlist_dialog_fragment", html);
    });
}

#[tokio::test]
async fn htmx_remove_item_dialog_fragment() {
    let app = janus_v2::database_router(seeded_memory_db().await);
    let html = htmx_get(&app, "/watchlists/41/items/101/remove").await;
    insta::with_settings!({ filters => html_filters() }, {
        insta::assert_snapshot!("htmx_remove_item_dialog_fragment", html);
    });
}

#[tokio::test]
async fn htmx_new_lineup_dialog_fragment() {
    let app = janus_v2::database_router(seeded_memory_db().await);
    let html = htmx_get(&app, "/rotations/new").await;
    insta::with_settings!({ filters => html_filters() }, {
        insta::assert_snapshot!("htmx_new_lineup_dialog_fragment", html);
    });
}

#[tokio::test]
async fn htmx_watch_now_fragment() {
    let database = seeded_memory_db().await;
    database
        .execute_raw(Statement::from_string(
            DbBackend::Sqlite,
            "UPDATE watchlists SET last_watched_at = '2024-01-01 00:00:00.000' WHERE id = 41"
                .to_owned(),
        ))
        .await
        .unwrap();
    let app = janus_v2::database_router(database);
    let html = htmx_get(&app, "/").await;
    insta::with_settings!({ filters => html_filters() }, {
        insta::assert_snapshot!("htmx_watch_now_fragment", html);
    });
}

#[tokio::test]
async fn htmx_search_custom_form_fragment() {
    let app = janus_v2::database_router(seeded_memory_db().await);
    let html = htmx_get(&app, "/search/custom").await;
    insta::with_settings!({ filters => html_filters() }, {
        insta::assert_snapshot!("htmx_search_custom_form_fragment", html);
    });
}

#[tokio::test]
async fn htmx_watched_toggle_oob_patch() {
    let app = janus_v2::database_router(seeded_memory_db().await);
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/101/watched")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("isWatched=true&unwatched=true"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let html = body(response).await;
    insta::with_settings!({ filters => html_filters() }, {
        insta::assert_snapshot!("htmx_watched_toggle_oob_patch", html);
    });
}

#[tokio::test]
async fn mcp_tools_list_catalog() {
    let app = janus_v2::database_router(seeded_memory_db().await);
    let session = mcp_session(&app, "snapshot-catalog").await;
    let listed = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            Some(&session),
        )
        .await,
    )
    .await;
    let mut catalog: Vec<Value> = listed["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| {
            let mut props: Vec<String> = tool["inputSchema"]["properties"]
                .as_object()
                .map(|map| map.keys().cloned().collect())
                .unwrap_or_default();
            props.sort();
            let mut required: Vec<String> = tool["inputSchema"]["required"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            required.sort();
            json!({
                "name": tool["name"],
                "annotations": tool["annotations"],
                "properties": props,
                "required": required,
            })
        })
        .collect();
    catalog.sort_by(|left, right| left["name"].as_str().cmp(&right["name"].as_str()));
    insta::assert_yaml_snapshot!("mcp_tools_list_catalog", catalog);
}

#[tokio::test]
async fn mcp_get_watchlist_envelope() {
    let app = janus_v2::database_router(seeded_memory_db().await);
    let session = mcp_session(&app, "snapshot-get-watchlist").await;
    let response = result(
        rpc(
            &app,
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "get_watchlist",
                    "arguments": { "watchlistId": 41 }
                }
            }),
            Some(&session),
        )
        .await,
    )
    .await;
    insta::assert_yaml_snapshot!("mcp_get_watchlist_envelope", response["structuredContent"], {
        ".items[].addedAt" => "[timestamp]",
        ".watchlist.stats.nextUnwatched.addedAt" => "[timestamp]",
    });
}

#[tokio::test]
async fn mcp_list_lineups_envelope() {
    let database = seeded_memory_db().await;
    database
        .execute_raw(Statement::from_string(
            DbBackend::Sqlite,
            "UPDATE watchlists SET last_watched_at = '2024-01-01 00:00:00.000' WHERE id = 41"
                .to_owned(),
        ))
        .await
        .unwrap();
    let app = janus_v2::database_router(database);
    let session = mcp_session(&app, "snapshot-list-lineups").await;
    let response = result(
        rpc(
            &app,
            json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": { "name": "list_lineups", "arguments": {} }
            }),
            Some(&session),
        )
        .await,
    )
    .await;
    insta::assert_yaml_snapshot!("mcp_list_lineups_envelope", response["structuredContent"], {
        ".lineups[].eligibleWatchlists[].stats.nextUnwatched.addedAt" => "[timestamp]",
        ".lineups[].configuredWatchlists[].stats.nextUnwatched.addedAt" => "[timestamp]",
    });
}
