mod common;

use axum::{body::Body, http::Request};
use common::{Fixture, body};
use tower::ServiceExt;

const ENTRY_ASSET_PATHS: &[&str] = &[
    "app.css",
    "app.js",
    "notification.js",
    "request-element.js",
    "watchlist-reorder-groups.js",
    "watchlist-dialog.js",
    "item-edit-fields.js",
    "search-watchlist-combobox.js",
    "vendor/htmx.min.js",
    "vendor/Sortable.min.js",
    "vendor/open-props.min.css",
];

#[tokio::test]
async fn shared_layout_references_every_versioned_entry_asset() {
    let layout = page_html("/watchlists").await;
    for path in ENTRY_ASSET_PATHS {
        let url = janus_v2::asset_url(path).expect(path);
        assert!(layout.contains(url), "{path} missing from {layout}");
    }
}

#[tokio::test]
async fn shared_layout_uses_importmap_and_module_scripts() {
    let layout = page_html("/watchlists").await;
    assert!(layout.contains("<script type=\"importmap\">"));
    assert!(layout.contains("<script type=\"module\""));
}

#[tokio::test]
async fn shared_layout_does_not_reference_unversioned_app_css() {
    let layout = page_html("/watchlists").await;
    assert!(!layout.contains("app.css\""));
}

#[tokio::test]
async fn page_scripts_follow_the_markup_they_control() {
    let lists = page_html("/watchlists").await;
    let detail = page_html("/watchlists/41").await;
    let dialog = janus_v2::asset_url("watchlist-dialog.js").unwrap();
    let edit = janus_v2::asset_url("item-edit-dialog.js").unwrap();
    let reorder = janus_v2::asset_url("watchlist-reorder.js").unwrap();

    assert!(lists.contains(dialog), "{dialog} missing from {lists}");
    assert!(!lists.contains(edit), "{edit} loaded on the lists page");
    assert!(
        !lists.contains(reorder),
        "{reorder} loaded on the lists page"
    );
    assert!(detail.contains(dialog), "{dialog} missing from {detail}");
    assert!(detail.contains(edit), "{edit} missing from {detail}");
    assert!(detail.contains(reorder), "{reorder} missing from {detail}");
}

async fn page_html(uri: &str) -> String {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let response = janus_v2::database_router(database)
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    body(response).await
}

#[test]
fn assets_without_a_browser_content_type_stay_private() {
    assert!(janus_v2::asset_url("vendor/README.md").is_none());
    assert!(janus_v2::asset_url("vendor/htmx.LICENSE").is_none());
}
