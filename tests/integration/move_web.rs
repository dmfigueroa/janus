use crate::common::seeded_memory_db;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use janus_v2::Watchlists;
use serde_json::{Value, json};
use tower::ServiceExt;

async fn body_text(response: axum::response::Response) -> String {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[tokio::test]
async fn move_dialog_excludes_source_and_parent_submit_moves_only_siblings() {
    let database = seeded_memory_db().await;
    let lists = Watchlists(database.clone());
    let app = janus_v2::database_router(database);
    let route = "/watchlists/41/items/101/move-parent";

    let dialog = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(route)
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dialog.status(), StatusCode::OK);
    let html = body_text(dialog).await;
    assert!(html.contains("Move show"));
    assert!(html.contains("data-move-destination=\"ΟΣ\""));
    assert!(!html.contains("data-move-destination=\"Café"));
    assert!(!html.contains("<script>"));

    let rejected = app
        .clone()
        .oneshot(
            Request::post(route)
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("destinationWatchlistId=99"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rejected.status(), StatusCode::OK);
    assert!(
        body_text(rejected)
            .await
            .contains("Destination watchlist not found.")
    );
    assert!(lists.item(41, 101).await.unwrap().is_some());

    let moved = app
        .clone()
        .oneshot(
            Request::post(route)
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("destinationWatchlistId=42"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(moved.status(), StatusCode::OK);
    assert_eq!(moved.headers()["hx-reswap"], "none");
    let trigger = moved.headers()["hx-trigger"].to_str().unwrap().to_owned();
    let html = body_text(moved).await;
    assert!(html.contains("hx-swap-oob=\"outerHTML\""), "{html}");
    let event: Value = serde_json::from_str(&trigger).unwrap();
    assert!(
        event["watchlist-item-moved"]["message"]
            .as_str()
            .unwrap()
            .contains("ΟΣ")
    );
    assert_eq!(event["watchlist-item-moved"]["affectedCount"], json!(2));
    for id in [101, 102] {
        assert!(lists.item(41, id).await.unwrap().is_none());
    }
    assert!(lists.item(41, 103).await.unwrap().is_some());
    let destination = lists.detail(42).await.unwrap().unwrap();
    let titles: Vec<_> = destination
        .items
        .iter()
        .map(|item| item.title.as_str())
        .collect();
    assert_eq!(titles, ["Opening <script>", "Second"]);

    let json_move = app
        .oneshot(
            Request::post("/watchlists/41/items/103/move")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"destinationWatchlistId":42}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(json_move.status(), StatusCode::OK);
    let outcome: Value = serde_json::from_str(&body_text(json_move).await).unwrap();
    assert_eq!(outcome["affectedCount"], json!(1));
    assert!(lists.item(41, 103).await.unwrap().is_none());
    let destination = lists.detail(42).await.unwrap().unwrap();
    assert!(destination.items.iter().any(|item| item.title == "Last"));
}
