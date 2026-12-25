use crate::common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{
    body, install_reject_rank_trigger, mcp_session, result, rpc, seed_gapped_watchlist, seeded_memory_db,
    set_release_mode,
};
use serde_json::{Value, json};
use tower::ServiceExt;

async fn ordered_item_ids(lists: &janus_v2::Watchlists, watchlist_id: i64) -> Vec<i64> {
    lists.detail(watchlist_id).await.unwrap().unwrap().items.iter().map(|item| item.id).collect()
}

fn json_reorder_body(moved: i64, reference: i64, position: &str) -> Body {
    Body::from(json!({"movedItemId":moved,"referenceItemId":reference,"position":position}).to_string())
}

#[tokio::test]
async fn reorder_moves_repairs_gaps_and_rejects_release_mode() {
    let database = seeded_memory_db().await;
    seed_gapped_watchlist(&database).await;
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database.clone());

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
                .header("content-type", "application/json")
                .body(json_reorder_body(102, 103, "after"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&body(response).await).unwrap()["success"], true);
    assert_eq!(ordered_item_ids(&lists, 41).await, vec![101, 103, 102]);

    let invalid = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
                .header("content-type", "application/json")
                .body(json_reorder_body(102, 999, "after"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&body(invalid).await).unwrap()["success"], false);
    assert_eq!(ordered_item_ids(&lists, 41).await, vec![101, 103, 102]);

    let repair = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/43/reorder")
                .header("content-type", "application/json")
                .body(json_reorder_body(202, 201, "after"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(repair.status(), StatusCode::OK);
    let gapped = lists.detail(43).await.unwrap().unwrap();
    assert_eq!(
        gapped.items.iter().map(|item| (item.id, item.custom_rank)).collect::<Vec<_>>(),
        vec![(201, Some(1)), (202, Some(2)), (203, Some(3)), (204, Some(4))]
    );

    let gapped_move = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/43/reorder")
                .header("content-type", "application/json")
                .body(json_reorder_body(204, 203, "before"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&body(gapped_move).await).unwrap(), json!({"success":true}));
    let detail = lists.detail(43).await.unwrap().unwrap();
    assert_eq!(
        detail.items.iter().map(|item| (item.id, item.custom_rank)).collect::<Vec<_>>(),
        vec![(201, Some(1)), (202, Some(2)), (204, Some(3)), (203, Some(4))]
    );

    set_release_mode(&database, 41, false).await;
    let release_rejection = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
                .header("content-type", "application/json")
                .body(json_reorder_body(102, 103, "after"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&body(release_rejection).await).unwrap()["code"], "not_custom_mode");
}

#[tokio::test]
async fn mcp_reorder_batch_isolates_invalid_and_internal_errors() {
    let database = seeded_memory_db().await;
    let app = janus_v2::database_router(database.clone());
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
    assert_eq!(response["structuredContent"]["results"][0]["code"], "invalid_reference");
    assert_eq!(response["structuredContent"]["results"][1]["code"], "reordered");

    install_reject_rank_trigger(&database).await;
    let failed = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"reorder_watchlist_items","arguments":{"reorders":[{"watchlistId":41,"movedItemId":101,"referenceItemId":102,"position":"after"},{}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(failed["structuredContent"]["results"][0]["code"], "internal_error");
    assert_eq!(
        failed["structuredContent"]["results"][0]["message"],
        "The operation failed unexpectedly. Verify its state before retrying."
    );
    assert!(failed["structuredContent"]["results"][0].get("watchlistId").is_none());
    assert_eq!(failed["structuredContent"]["results"][1]["code"], "validation_error");
}

#[tokio::test]
async fn failed_rank_write_rolls_back_to_prior_order() {
    let database = seeded_memory_db().await;
    let app = janus_v2::database_router(database.clone());
    let request = || {
        Request::builder()
            .method("POST")
            .uri("/watchlists/41/reorder")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"movedItemId":102,"referenceItemId":103,"position":"after"}"#))
            .unwrap()
    };
    let lists = janus_v2::Watchlists(database.clone());
    let before = lists.detail(41).await.unwrap().unwrap();
    install_reject_rank_trigger(&database).await;
    assert_eq!(
        serde_json::from_str::<Value>(&body(app.oneshot(request()).await.unwrap()).await).unwrap()["success"],
        false
    );
    assert_eq!(lists.detail(41).await.unwrap().unwrap(), before);
}

#[tokio::test]
async fn web_reorder_rejects_invalid_inputs() {
    let database = seeded_memory_db().await;
    let lists = janus_v2::Watchlists(database.clone());
    let before = lists.detail(41).await.unwrap().unwrap();
    let app = janus_v2::database_router(database);

    for (moved, reference, position, code, message) in [
        (102, 103, "sideways", "validation_error", "Invalid position"),
        (102, 102, "after", "invalid_reorder", "Moved item and reference item must differ"),
        (999, 103, "before", "invalid_item", "Moved item does not belong to this watchlist"),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/watchlists/41/reorder")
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
        assert_eq!(lists.detail(41).await.unwrap().unwrap(), before);
    }
}

#[tokio::test]
async fn htmx_reorder_returns_html_with_authoritative_order() {
    let database = seeded_memory_db().await;
    let app = janus_v2::database_router(database);

    let saved = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder?unwatched=false")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("movedItemId=102&referenceItemId=103&position=after"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(saved.status(), StatusCode::OK);
    assert!(saved.headers()["content-type"].to_str().unwrap().starts_with("text/html"));
    let html = body(saved).await;
    assert!(html.contains("Order saved."), "{html}");
    assert!(!html.contains("<!doctype"));
    assert!(html.find("data-item-id=\"103\"").unwrap() < html.find("data-item-id=\"102\"").unwrap());

    let error_html = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder?unwatched=false")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("movedItemId=102&referenceItemId=999&position=after"))
                .unwrap(),
        )
        .await
        .unwrap();
    let error_body = body(error_html).await;
    assert!(error_body.contains("Reference item does not belong to this watchlist"), "{error_body}");
    assert!(error_body.find("data-item-id=\"103\"").unwrap() < error_body.find("data-item-id=\"102\"").unwrap());

    let filtered = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder?query=nonexistent-title")
                .header("accept", "text/html")
                .header("content-type", "application/json")
                .body(json_reorder_body(102, 103, "after"))
                .unwrap(),
        )
        .await
        .unwrap();
    let filtered_body = body(filtered).await;
    assert!(filtered_body.contains("Order saved."));
    assert!(filtered_body.contains("?query=nonexistent-title&amp;unwatched=true"));
    assert!(filtered_body.contains("No items match these filters."));
    assert!(!filtered_body.contains("data-item-id="));
}
