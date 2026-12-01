mod common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{Fixture, SqliteLock, body, change_v1, mcp_session, result, rpc};
use serde_json::{Value, json};
use tower::ServiceExt;

async fn ordered_item_ids(lists: &janus_v2::Watchlists, watchlist_id: i64) -> Vec<i64> {
    lists
        .detail(watchlist_id)
        .await
        .unwrap()
        .unwrap()
        .items
        .iter()
        .map(|item| item.id)
        .collect()
}

fn json_reorder_body(moved: i64, reference: i64, position: &str) -> Body {
    Body::from(
        json!({"movedItemId":moved,"referenceItemId":reference,"position":position}).to_string(),
    )
}

#[tokio::test]
async fn reorder_after_valid_reference_succeeds() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database);
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41/reorder")
                .header("content-type", "application/json")
                .body(json_reorder_body(102, 103, "after"))
                .unwrap(),
        )
        .await
        .unwrap();
    let result: Value = serde_json::from_str(&body(response).await).unwrap();
    assert_eq!(result["success"], true);
    assert_eq!(ordered_item_ids(&lists, 41).await, vec![101, 103, 102]);
}

#[tokio::test]
async fn reorder_invalid_reference_keeps_existing_order() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database);
    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41/reorder")
                .header("content-type", "application/json")
                .body(json_reorder_body(102, 103, "after"))
                .unwrap(),
        )
        .await
        .unwrap();
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41/reorder")
                .header("content-type", "application/json")
                .body(json_reorder_body(102, 999, "after"))
                .unwrap(),
        )
        .await
        .unwrap();
    let result: Value = serde_json::from_str(&body(response).await).unwrap();
    assert_eq!(result["success"], false);
    assert_eq!(ordered_item_ids(&lists, 41).await, vec![101, 103, 102]);
}

#[tokio::test]
async fn reorder_renumbers_the_complete_order_when_v1_ranks_have_gaps() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "gapped");
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = janus_v2::Watchlists(database.clone());
    assert_eq!(ordered_item_ids(&lists, 43).await, vec![201, 202, 203, 204]);
    let app = janus_v2::database_router(database);
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/43/reorder")
                .header("content-type", "application/json")
                .body(json_reorder_body(204, 203, "before"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&body(response).await).unwrap(),
        json!({"success":true})
    );
    change_v1(&fixture, "check-gapped-reorder");
    let reopened = janus_v2::Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    assert_eq!(
        ordered_item_ids(&reopened, 43).await,
        vec![201, 202, 204, 203]
    );
}

#[tokio::test]
async fn noop_reorder_opportunistically_repairs_gapped_ranks() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "gapped");
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database.clone());

    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/43/reorder")
                .header("content-type", "application/json")
                .body(json_reorder_body(202, 201, "after"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let detail = janus_v2::Watchlists(database)
        .detail(43)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        detail
            .items
            .iter()
            .map(|item| (item.id, item.custom_rank))
            .collect::<Vec<_>>(),
        vec![
            (201, Some(1)),
            (202, Some(2)),
            (203, Some(3)),
            (204, Some(4)),
        ]
    );
}

#[tokio::test]
async fn mcp_reorder_batch_isolates_invalid_reference() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);
    let session = mcp_session(&app, "reorder-batch").await;
    let response = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"reorder_watchlist_items","arguments":{"reorders":[{"watchlistId":41,"movedItemId":102,"referenceItemId":999,"position":"after"},{"watchlistId":41,"movedItemId":102,"referenceItemId":103,"position":"after"}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(
        response["structuredContent"]["results"][0]["code"],
        "invalid_reference"
    );
    assert_eq!(
        response["structuredContent"]["results"][1]["code"],
        "reordered"
    );
}

#[tokio::test]
async fn mcp_reorder_is_visible_after_reopen() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);
    let session = mcp_session(&app, "reorder-reopen").await;
    let _ = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"reorder_watchlist_items","arguments":{"reorders":[{"watchlistId":41,"movedItemId":102,"referenceItemId":103,"position":"after"}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let reopened = janus_v2::Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    assert_eq!(ordered_item_ids(&reopened, 41).await, vec![101, 103, 102]);
}

#[tokio::test]
async fn mcp_reorder_internal_error_isolates_later_validation() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);
    let session = mcp_session(&app, "reorder-internal").await;
    let _ = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"reorder_watchlist_items","arguments":{"reorders":[{"watchlistId":41,"movedItemId":102,"referenceItemId":103,"position":"after"}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    change_v1(&fixture, "reject-rank");
    let failed = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"reorder_watchlist_items","arguments":{"reorders":[{"watchlistId":41,"movedItemId":101,"referenceItemId":102,"position":"after"},{}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(
        failed["structuredContent"]["results"][0]["code"],
        "internal_error"
    );
    assert_eq!(
        failed["structuredContent"]["results"][0]["message"],
        "The operation failed unexpectedly. Verify its state before retrying."
    );
    assert!(
        failed["structuredContent"]["results"][0]
            .get("watchlistId")
            .is_none()
    );
    assert_eq!(
        failed["structuredContent"]["results"][1]["code"],
        "validation_error"
    );
}

#[tokio::test]
async fn mcp_reorder_malformed_position_is_tool_error() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);
    let session = mcp_session(&app, "reorder-malformed").await;
    let malformed = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"reorder_watchlist_items","arguments":{"reorders":[{"watchlistId":41,"movedItemId":101,"referenceItemId":102,"position":"sideways"}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(malformed["isError"], true, "{malformed}");
}

#[tokio::test]
async fn successful_reorder_round_trips_through_v1() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database.clone());
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41/reorder")
                .header("content-type", "application/json")
                .body(json_reorder_body(102, 103, "after"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&body(response).await).unwrap()["success"],
        true
    );
    change_v1(&fixture, "check-reorder");
    let lists = janus_v2::Watchlists(database);
    assert_eq!(lists.detail(41).await.unwrap().unwrap().items[0].id, 102);
}

#[tokio::test]
async fn failed_rank_write_rolls_back_to_prior_order() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database.clone());
    let request = || {
        Request::builder()
            .method("POST")
            .uri("/v2/watchlists/41/reorder")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"movedItemId":102,"referenceItemId":103,"position":"after"}"#,
            ))
            .unwrap()
    };
    assert_eq!(
        serde_json::from_str::<Value>(&body(app.clone().oneshot(request()).await.unwrap()).await)
            .unwrap()["success"],
        true
    );
    change_v1(&fixture, "check-reorder");
    let lists = janus_v2::Watchlists(database);
    let before = lists.detail(41).await.unwrap().unwrap();
    change_v1(&fixture, "reject-rank");
    assert_eq!(
        serde_json::from_str::<Value>(&body(app.oneshot(request()).await.unwrap()).await).unwrap()
            ["success"],
        false
    );
    assert_eq!(lists.detail(41).await.unwrap().unwrap(), before);
}

#[tokio::test]
async fn reorder_writer_contention_is_bounded() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = janus_v2::Watchlists(database.clone());
    let before = lists.detail(41).await.unwrap().unwrap();
    let app = janus_v2::database_router(database);
    let request = || {
        Request::builder()
            .method("POST")
            .uri("/v2/watchlists/41/reorder")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"movedItemId":102,"referenceItemId":103,"position":"after"}"#,
            ))
            .unwrap()
    };
    let lock = SqliteLock::acquire(&fixture.0, "immediate");
    let response =
        tokio::time::timeout(std::time::Duration::from_secs(7), app.oneshot(request())).await;
    lock.release();
    let result: Value = serde_json::from_str(
        &body(response.expect("write contention must be bounded").unwrap()).await,
    )
    .unwrap();
    assert_eq!(result["code"], "internal_error");
    assert_eq!(lists.detail(41).await.unwrap().unwrap(), before);
}

#[tokio::test]
async fn release_mode_rejects_reorder() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release");
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);
    let result: Value = serde_json::from_str(
        &body(
            app.oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v2/watchlists/41/reorder")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"movedItemId":102,"referenceItemId":103,"position":"after"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap(),
        )
        .await,
    )
    .unwrap();
    assert_eq!(result["code"], "not_custom_mode");
}

#[tokio::test]
async fn web_reorder_preserves_validation_and_domain_failure_contracts() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = janus_v2::Watchlists(database.clone());
    let before = lists.detail(41).await.unwrap().unwrap();
    let app = janus_v2::database_router(database);
    for (moved, reference, position, code, message) in [
        (102, 103, "sideways", "validation_error", "Invalid position"),
        (
            102,
            102,
            "sideways",
            "invalid_reorder",
            "Moved item and reference item must differ",
        ),
        (
            102,
            102,
            "after",
            "invalid_reorder",
            "Moved item and reference item must differ",
        ),
        (
            999,
            103,
            "before",
            "invalid_item",
            "Moved item does not belong to this watchlist",
        ),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v2/watchlists/41/reorder")
                    .header("content-type", "application/json")
                    .body(json_reorder_body(moved, reference, position))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            serde_json::from_str::<Value>(&body(response).await).unwrap(),
            json!({"success":false,"code":code,"message":message})
        );
    }
    assert_eq!(lists.detail(41).await.unwrap().unwrap(), before);
}

#[tokio::test]
async fn htmx_reorder_returns_html_with_authoritative_order() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41/reorder?unwatched=false")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(
                    "movedItemId=102&referenceItemId=103&position=after",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    let html = body(response).await;
    assert!(html.contains("Order saved."), "{html}");
    assert!(!html.contains("<!doctype"));
    assert!(
        html.find("data-item-id=\"103\"").unwrap() < html.find("data-item-id=\"102\"").unwrap()
    );
}

#[tokio::test]
async fn htmx_reorder_domain_error_keeps_authoritative_order() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);
    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41/reorder?unwatched=false")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(
                    "movedItemId=102&referenceItemId=103&position=after",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41/reorder?unwatched=false")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(
                    "movedItemId=102&referenceItemId=999&position=after",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let html = body(response).await;
    assert!(
        html.contains("Reference item does not belong to this watchlist"),
        "{html}"
    );
    assert!(!html.contains("<!doctype"));
    assert!(
        html.find("data-item-id=\"103\"").unwrap() < html.find("data-item-id=\"102\"").unwrap()
    );
}

#[tokio::test]
async fn json_input_can_request_filtered_html_with_accept_header() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41/reorder?query=nonexistent-title")
                .header("accept", "text/html")
                .header("content-type", "application/json")
                .body(json_reorder_body(102, 103, "after"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    let html = body(response).await;
    assert!(html.contains("Order saved."));
    assert!(html.contains("?query=nonexistent-title&amp;unwatched=true"));
    assert!(html.contains("No items match these filters."));
    assert!(!html.contains("data-item-id="));
}
