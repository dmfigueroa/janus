mod common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{Fixture, body, change_v1};
use tower::ServiceExt;

async fn detail_app(fixture: &Fixture) -> axum::Router {
    janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap())
}

#[tokio::test]
async fn existing_watchlist_escapes_titles_and_posters() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;
    let html = body(
        app.oneshot(
            Request::builder()
                .uri("/v2/watchlists/41")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(html.contains("Café 東京 &#60;collection&#62;"), "{html}");
    assert!(html.contains("Opening &#60;script&#62;"));
    assert!(!html.contains("Opening <script>"));
    assert!(html.contains("https://image.tmdb.org/t/p/w200/poster.jpg"));
    assert!(html.contains("https://images.example/poster.jpg"));
}

#[tokio::test]
async fn existing_watchlist_renders_timeline_reorder_chrome() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;
    let html = body(
        app.oneshot(
            Request::builder()
                .uri("/v2/watchlists/41")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(html.contains("class=\"timeline\""), "{html}");
    assert!(html.contains("<watchlist-reorder"), "{html}");
    assert!(!html.contains("data-mode=\"custom\""), "{html}");
    assert!(html.contains("id=\"reorder-recovery\""), "{html}");
    assert!(html.contains("closedby=\"any\""), "{html}");
    assert!(html.contains("id=\"watchlist-dialog-help\""), "{html}");
    assert!(
        html.contains("aria-describedby=\"watchlist-dialog-help\""),
        "{html}"
    );
    assert!(
        html.contains("data-watchlist-dialog-open=\"edit\""),
        "{html}"
    );
    assert!(html.contains("hx-post=\"/v2/watchlists/41\""), "{html}");
    assert!(
        html.contains("value=\"Café 東京 &#60;collection&#62;\""),
        "{html}"
    );
    assert!(
        html.contains("hx-post=\"/v2/watchlists/41/reorder?query=&amp;unwatched=true\""),
        "{html}"
    );
    assert!(
        html.contains(janus_v2::asset_url("vendor/Sortable.min.js").unwrap()),
        "watchlist detail must load Sortable.min.js"
    );
    assert!(
        html.contains(janus_v2::asset_url("watchlist-reorder.js").unwrap()),
        "watchlist detail must load watchlist-reorder.js"
    );
}

#[tokio::test]
async fn existing_watchlist_keeps_release_item_order() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;
    let html = body(
        app.oneshot(
            Request::builder()
                .uri("/v2/watchlists/41")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(html.contains("<details class=\"watched-run\">"), "{html}");
    assert!(
        html.find("data-item-id=\"102\"").unwrap() < html.find("data-item-id=\"101\"").unwrap()
    );
    assert!(
        html.find("data-item-id=\"101\"").unwrap() < html.find("data-item-id=\"103\"").unwrap()
    );
}

#[tokio::test]
async fn existing_watchlist_filters_unwatched_query() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;
    let filtered = body(
        app.oneshot(
            Request::builder()
                .uri("/v2/watchlists/41?query=show&unwatched=true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(filtered.contains("data-item-id=\"101\""));
    assert!(filtered.contains("<details class=\"watched-run\">"));
    assert!(!filtered.contains("data-item-id=\"103\""));
}

#[tokio::test]
async fn missing_watchlist_detail_is_not_found() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/v2/watchlists/999")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn watchlist_detail_reads_do_not_write_database_bytes() {
    let fixture = Fixture::v1().await;
    let before = std::fs::read(&fixture.0).unwrap();
    let app = detail_app(&fixture).await;
    let _ = body(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/v2/watchlists/41")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    let _ = app
        .oneshot(
            Request::builder()
                .uri("/v2/watchlists/41?query=show&unwatched=true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(&fixture.0).unwrap(),
        before,
        "reads must preserve database bytes, schema and migration metadata"
    );
}

#[tokio::test]
async fn watchlist_home_renders_v1_cards_and_create_dialog() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/v2/watchlists")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()["vary"],
        "HX-Request, HX-History-Restore-Request, Accept"
    );
    assert_eq!(response.headers()["cache-control"], "no-cache");
    let html = body(response).await;
    assert!(
        html.contains("<h1 class=\"home-title\">My Lists</h1>"),
        "{html}"
    );
    assert!(html.contains("2 watchlists, 3 items"), "{html}");
    assert!(html.contains("class=\"watchlist-card\""), "{html}");
    assert!(html.contains("href=\"/v2/watchlists/41\""), "{html}");
    assert!(html.contains("href=\"/v2/watchlists/42\""), "{html}");
    assert!(html.contains("1 of 3 watched"), "{html}");
    assert!(html.contains("class=\"cover-placeholder\""), "{html}");
    assert!(
        html.contains("Next: E1 • Opening &#60;script&#62;"),
        "{html}"
    );
    assert!(html.contains("role=\"progressbar\""), "{html}");
    assert!(html.contains("aria-label=\"Primary navigation\""), "{html}");
    assert!(!html.contains("Completed (0)"), "{html}");
    assert!(
        html.contains("data-watchlist-dialog-open=\"create\""),
        "{html}"
    );
    assert!(html.contains("<watchlist-dialog>"), "{html}");
    assert!(html.contains("id=\"watchlist-dialog\""), "{html}");
    assert!(html.contains("id=\"home-totals\""), "{html}");
    assert!(!html.contains("role=\"button\""), "{html}");
    let browser_start = html.find("<watchlist-browser").unwrap();
    let browser_end = html.find("</watchlist-browser>").unwrap();
    let refresh_index = html.find("id=\"watchlist-refresh\"").unwrap();
    assert!(
        refresh_index > browser_start && refresh_index < browser_end,
        "watchlist-refresh must live inside watchlist-browser"
    );
    assert!(
        html.contains("hx-select-oob=\"#watchlist-form, #home-totals\""),
        "{html}"
    );
    assert!(
        !html.contains(janus_v2::asset_url("vendor/Sortable.min.js").unwrap()),
        "watchlists home must not load Sortable.min.js"
    );
    assert!(
        !html.contains(janus_v2::asset_url("watchlist-reorder.js").unwrap()),
        "watchlists home must not load watchlist-reorder.js"
    );
    assert!(html.contains("hx-post=\"/v2/watchlists\""), "{html}");
    assert!(html.contains("Create New List"), "{html}");
}

#[tokio::test]
async fn watchlist_home_honors_etag_not_modified() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v2/watchlists")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let etag = response.headers()["etag"].to_str().unwrap().to_string();
    let not_modified = app
        .oneshot(
            Request::builder()
                .uri("/v2/watchlists")
                .header("if-none-match", &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(not_modified.status(), StatusCode::NOT_MODIFIED);
}

#[tokio::test]
async fn watchlist_home_json_search_returns_matching_cards() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;
    let json_response = app
        .oneshot(
            Request::builder()
                .uri("/v2/watchlists?query=caf%C3%A9")
                .header("accept", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(json_response.headers()["content-type"], "application/json");
    let json: serde_json::Value = serde_json::from_str(&body(json_response).await).unwrap();
    assert_eq!(json["query"], "café");
    assert_eq!(json["sections"][0]["cards"][0]["id"], 41);
}

#[tokio::test]
async fn watchlist_detail_shares_primary_navigation() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;
    let detail = body(
        app.oneshot(
            Request::builder()
                .uri("/v2/watchlists/41")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(
        detail.contains("aria-label=\"Primary navigation\""),
        "{detail}"
    );
    assert!(detail.contains("href=\"/v2/watchlists\""), "{detail}");
}

#[tokio::test]
async fn watchlist_home_search_matches_unicode_nfc() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "many");
    let app = detail_app(&fixture).await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/v2/watchlists?query=CAFE%CC%81")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let html = body(response).await;
    assert!(html.contains("Search results"), "{html}");
    assert!(html.contains("1 of 62 watchlists"), "{html}");
    assert!(html.contains("href=\"/v2/watchlists/41\""), "{html}");
    assert!(!html.contains("href=\"/v2/watchlists/42\""), "{html}");
}

#[tokio::test]
async fn watchlist_home_htmx_search_pages_browse_fragment() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "many");
    let app = detail_app(&fixture).await;
    let fragment = body(
        app.oneshot(
            Request::builder()
                .uri("/v2/watchlists?query=list")
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(fragment.contains("id=\"watchlist-browse\""), "{fragment}");
    assert!(
        fragment.contains("id=\"home-totals\" class=\"home-totals\" hx-swap-oob=\"outerHTML\""),
        "{fragment}"
    );
    assert!(!fragment.contains("<html"), "{fragment}");
    assert!(fragment.contains("Bulk list 00"), "{fragment}");
    assert!(fragment.contains("Next page"), "{fragment}");
}

#[tokio::test]
async fn watchlist_home_history_restore_returns_full_document() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "many");
    let app = detail_app(&fixture).await;
    let restored = body(
        app.oneshot(
            Request::builder()
                .uri("/v2/watchlists?query=list")
                .header("hx-request", "true")
                .header("hx-history-restore-request", "true")
                .header("accept", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(restored.contains("<!doctype html>"), "{restored}");
    assert!(restored.contains("id=\"watchlist-search\""), "{restored}");
    assert!(
        restored.contains("aria-label=\"Primary navigation\""),
        "{restored}"
    );
}

#[tokio::test]
async fn watchlist_home_empty_search_shows_clear_affordance() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "many");
    let app = detail_app(&fixture).await;
    let empty = body(
        app.oneshot(
            Request::builder()
                .uri("/v2/watchlists?query=missing")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(
        empty.contains("No watchlists match your search."),
        "{empty}"
    );
    assert!(empty.contains("Clear search"), "{empty}");
}
