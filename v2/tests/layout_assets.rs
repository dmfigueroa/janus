mod common;

use axum::{body::Body, http::Request};
use common::{Fixture, body};
use tower::ServiceExt;

const ENTRY_ASSET_PATHS: &[&str] = &[
    "app.css",
    "app.js",
    "notifications.js",
    "watchlist-reorder-groups.js",
    "watchlist-dialog.js",
    "item-edit-fields.js",
    "item-edit-dialog.js",
    "search-watchlist-combobox.js",
    "vendor/htmx.min.js",
    "vendor/open-props.min.css",
];

const DETAIL_REORDER_ASSET_PATHS: &[&str] = &["watchlist-reorder.js", "vendor/Sortable.min.js"];

#[tokio::test]
async fn shared_layout_references_every_versioned_entry_asset() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);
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
    let layout = body(response).await;
    for path in ENTRY_ASSET_PATHS {
        let url = janus_v2::asset_url(path).expect(path);
        assert!(layout.contains(url), "{path} missing from {layout}");
    }
    for path in DETAIL_REORDER_ASSET_PATHS {
        let url = janus_v2::asset_url(path).expect(path);
        assert!(
            !layout.contains(url),
            "detail-only {path} loaded on /v2/watchlists"
        );
    }

    let detail_response = app
        .oneshot(
            Request::builder()
                .uri("/v2/watchlists/41")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let detail = body(detail_response).await;
    for path in DETAIL_REORDER_ASSET_PATHS {
        let url = janus_v2::asset_url(path).expect(path);
        assert!(detail.contains(url), "{path} missing from {detail}");
    }
}

#[tokio::test]
async fn shared_layout_uses_importmap_and_module_scripts() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let response = janus_v2::database_router(database)
        .oneshot(
            Request::builder()
                .uri("/v2/watchlists")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let layout = body(response).await;
    assert!(layout.contains("<script type=\"importmap\">"));
    assert!(layout.contains("<script type=\"module\""));
}

#[tokio::test]
async fn shared_layout_does_not_reference_unversioned_app_css() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let response = janus_v2::database_router(database)
        .oneshot(
            Request::builder()
                .uri("/v2/watchlists")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let layout = body(response).await;
    assert!(!layout.contains("app.css\""));
}

#[test]
fn assets_without_a_browser_content_type_stay_private() {
    assert!(janus_v2::asset_url("vendor/README.md").is_none());
    assert!(janus_v2::asset_url("vendor/htmx.LICENSE").is_none());
}
