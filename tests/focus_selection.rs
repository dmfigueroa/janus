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

#[tokio::test]
async fn view_cookie_and_htmx_switch_split_index_and_reel_markup() {
    let fixture = Fixture::v1().await;
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());

    let index_response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(index_response.status(), 200);
    assert_eq!(index_response.headers()["vary"], "Cookie");
    let index_html = body(index_response).await;
    assert!(index_html.contains("data-view=\"index\""), "{index_html}");
    assert!(!index_html.contains("class=\"queue-pick\""), "{index_html}");
    assert!(
        !index_html.contains("class=\"index-details\""),
        "{index_html}"
    );
    assert!(
        index_html.contains("hx-get=\"/watchlists/41/items/101/details\""),
        "{index_html}"
    );

    let switched = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/view")
                .header("HX-Request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("view=reel&query=&unwatched=false"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(switched.status(), 200);
    let set_cookie = switched.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(
        set_cookie.starts_with("janus_watchlist_view=reel;"),
        "{set_cookie}"
    );
    let switched_html = body(switched).await;
    assert!(
        switched_html.contains("data-view=\"reel\""),
        "{switched_html}"
    );
    assert!(
        switched_html.contains("class=\"queue-pick\""),
        "{switched_html}"
    );
    assert!(
        !switched_html.contains("class=\"index-accordion\""),
        "{switched_html}"
    );

    let reel_page = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41")
                .header("cookie", "janus_watchlist_view=reel")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reel_page.status(), 200);
    assert_eq!(reel_page.headers()["vary"], "Cookie");
    let reel_html = body(reel_page).await;
    assert!(reel_html.contains("data-view=\"reel\""), "{reel_html}");
    assert!(reel_html.contains("class=\"queue-pick\""), "{reel_html}");
    assert!(
        !reel_html.contains("class=\"index-accordion\""),
        "{reel_html}"
    );

    let reel_watched_run = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/watched-run?start=102")
                .header("cookie", "janus_watchlist_view=reel")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reel_watched_run.status(), 200);
    let run_html = body(reel_watched_run).await;
    assert!(run_html.contains("class=\"queue-pick\""), "{run_html}");
    assert!(
        !run_html.contains("class=\"index-accordion\""),
        "{run_html}"
    );

    let details = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/items/101/details")
                .header("HX-Request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(details.status(), 200);
    let details_html = body(details).await;
    assert!(
        details_html.contains("class=\"index-panel-body\""),
        "{details_html}"
    );
    assert!(
        details_html.contains("class=\"index-details\""),
        "{details_html}"
    );

    let missing_details = app
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/items/999999/details")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_details.status(), 404);
}
