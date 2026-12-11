mod common;

use axum::{body::Body, http::Request};
use common::{Fixture, body};
use tower::ServiceExt;

#[tokio::test]
async fn focus_selection_returns_only_card_and_changed_selection_buttons() {
    let fixture = Fixture::v1().await;
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());
    let response = app
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/focus/103?focus=101")
                .header("HX-Request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let html = body(response).await;
    assert!(html.contains("id=\"queue-focus\""));
    assert!(html.contains("id=\"timeline-focus\" name=\"focus\" value=\"103\""));
    assert!(html.contains("id=\"focus-item-101\""));
    assert!(html.contains("id=\"focus-item-103\""));
    assert_eq!(html.matches("class=\"queue-pick\"").count(), 2);
    assert_eq!(html.matches("hx-swap-oob=\"outerHTML\"").count(), 2);
    assert!(!html.contains("class=\"timeline\""));
    assert!(!html.contains("<article"));
    assert!(!html.contains("<html"));
}

#[tokio::test]
async fn selecting_same_focus_returns_one_button_and_missing_watchlist_returns_not_found() {
    let fixture = Fixture::v1().await;
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/focus/103?focus=103&query=Last")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let html = body(response).await;
    assert_eq!(html.matches("class=\"queue-pick\"").count(), 1);
    assert!(html.contains("aria-pressed=\"true\""));
    let missing = app
        .oneshot(
            Request::builder()
                .uri("/watchlists/9999/focus/103")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing.status(), 404);
}

#[tokio::test]
async fn watched_and_reorder_forms_keep_the_focus_included_in_the_request_body() {
    let fixture = Fixture::v1().await;
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());
    let watched = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/102/watched")
                .header("HX-Request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("isWatched=false&focus=103"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(watched.status(), 200);
    assert!(body(watched).await.contains("<h3 dir=\"auto\">Last</h3>"));
    let reordered = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
                .header("HX-Request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(
                    "movedItemId=101&referenceItemId=103&position=before&focus=103",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reordered.status(), 200);
    assert!(body(reordered).await.contains("<h3 dir=\"auto\">Last</h3>"));
}

#[tokio::test]
async fn automatic_focus_is_deselected_without_pinning_the_default_for_later_writes() {
    let fixture = Fixture::v1().await;
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());
    let page = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(
        body(page)
            .await
            .contains("name=\"focus\" value=\"101\" disabled")
    );
    let selected = app
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/focus/103")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let html = body(selected).await;
    assert!(html.contains("id=\"focus-item-101\""));
    assert!(html.contains("id=\"focus-item-103\""));
    assert_eq!(html.matches("aria-pressed=\"true\"").count(), 1);
}
