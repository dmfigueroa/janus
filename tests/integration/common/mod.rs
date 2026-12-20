#![allow(dead_code)]

pub mod fixtures;
pub mod mcp_contract;

pub use fixtures::{
    HeldWrite, SqliteLock, TempDb, empty_memory_db, install_reject_item_title_trigger,
    install_reject_rank_trigger, mark_all_watched, seed_baseline, seed_bulk_watchlists,
    seed_gapped_watchlist, seed_many_watchlists, seed_release_tie_breaks, seed_unranked_in_release,
    seeded_memory_db, set_release_mode, set_rollback_journal,
};

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{Value, json};
use tower::ServiceExt;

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
