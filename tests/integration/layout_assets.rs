use crate::common;

use axum::{body::Body, http::Request};
use common::{body, seeded_memory_db};
use tower::ServiceExt;

const ENTRY_ASSET_PATHS: &[&str] = &[
    "app.css",
    "view-transitions.css",
    "app.js",
    "page-events.js",
    "view-transition-targets.js",
    "view-transitions.js",
    "watchlist-reorder-groups.js",
    "vendor/htmx.min.js",
    "vendor/open-props.min.css",
    "favicon.png",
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
    let transitions_url = janus_v2::asset_url("view-transitions.js").unwrap();
    let importmap_pos = layout.find("<script type=\"importmap\">").expect("importmap missing");
    let blocking_tag = format!(r#"<script type="module" async blocking="render" src="{transitions_url}"></script>"#);
    let module_pos = layout.find(&blocking_tag).expect("blocking view-transitions.js module missing");
    assert!(importmap_pos < module_pos, "importmap must precede view-transitions.js module");
    assert!(layout.contains(r##"<link rel="expect" href="#primary-nav" blocking="render" />"##));
    assert!(layout.contains("id=\"primary-nav\""));
    assert!(layout.contains("<script type=\"module\""));
}

#[tokio::test]
async fn shared_layout_does_not_reference_unversioned_app_css() {
    let layout = page_html("/watchlists").await;
    assert!(!layout.contains("app.css\""));
}

#[tokio::test]
async fn shared_layout_includes_meta_description_and_icon_sprite() {
    let layout = page_html("/watchlists").await;
    assert!(layout.contains("<meta\n      name=\"description\"") || layout.contains("name=\"description\""));
    assert!(layout.contains("id=\"janus-icon-card-menu\""));
    assert!(layout.contains("id=\"janus-icon-card-watch\""));
    assert!(layout.contains("id=\"janus-icon-card-skip\""));
    assert!(layout.contains("id=\"janus-icon-card-trash\""));
    assert!(layout.contains("id=\"janus-icon-grip\""));
    assert!(layout.contains("id=\"janus-icon-chevron-down\""));
    assert!(layout.contains("id=\"janus-icon-item-menu\""));
    assert!(layout.contains("id=\"janus-icon-item-check\""));
    assert!(layout.contains("id=\"janus-icon-plus\""));
    assert!(layout.contains("id=\"janus-icon-star\""));
}

#[tokio::test]
async fn page_scripts_follow_the_markup_they_control() {
    let lists = page_html("/watchlists").await;
    let detail = page_html("/watchlists/41").await;
    let release = page_html("/watchlists/42").await;
    let rotations = page_html("/rotations").await;
    let reorder = janus_v2::asset_url("watchlist-reorder.js").unwrap();
    let sortable = janus_v2::asset_url("vendor/Sortable.min.js").unwrap();
    let merge = janus_v2::asset_url("watchlist-merge.js").unwrap();

    assert!(lists.contains(merge), "{merge} missing from {lists}");
    assert!(!lists.contains(reorder), "{reorder} loaded on the lists page");
    assert!(!lists.contains(sortable), "{sortable} loaded on the lists page");
    assert!(!detail.contains(merge), "{merge} loaded on detail page");
    assert!(!release.contains(reorder));
    assert!(!release.contains(sortable));
    let (main, _) = detail.split_once("</main>").unwrap();
    let (_, scripts) = main.split_once("<watchlist-reorder").unwrap();
    let (_, after_sortable) = scripts.split_once(sortable).unwrap();
    assert!(after_sortable.contains(reorder));
    assert!(rotations.contains(sortable), "{sortable} missing from {rotations}");
}

#[tokio::test]
async fn route_stylesheets_follow_the_pages_they_style() {
    let lists = page_html("/watchlists").await;
    let detail = page_html("/watchlists/41").await;
    let search = page_html("/search").await;
    let watch_now = page_html("/").await;
    let rotations = page_html("/rotations").await;

    let detail_css = janus_v2::asset_url("watchlist-detail.css").unwrap();
    let search_css = janus_v2::asset_url("search.css").unwrap();
    let lineups_css = janus_v2::asset_url("lineups.css").unwrap();

    assert!(!lists.contains(detail_css), "{detail_css} loaded on /watchlists");
    assert!(!lists.contains(search_css), "{search_css} loaded on /watchlists");
    assert!(!lists.contains(lineups_css), "{lineups_css} loaded on /watchlists");

    assert!(detail.contains(detail_css), "{detail_css} missing from /watchlists/41");
    assert!(!detail.contains(search_css), "{search_css} loaded on /watchlists/41");
    assert!(!detail.contains(lineups_css), "{lineups_css} loaded on /watchlists/41");

    assert!(search.contains(search_css), "{search_css} missing from /search");
    assert!(!search.contains(detail_css), "{detail_css} loaded on /search");
    assert!(!search.contains(lineups_css), "{lineups_css} loaded on /search");

    assert!(watch_now.contains(lineups_css), "{lineups_css} missing from /");
    assert!(rotations.contains(lineups_css), "{lineups_css} missing from /rotations");
}

#[test]
fn embedded_css_preserves_original_source_bytes() {
    let embedded =
        janus_v2::static_assets().iter().find(|asset| asset.path == "app.css").expect("app.css must be embedded");
    let source = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/static/app.css")).expect("source app.css");
    assert_eq!(embedded.bytes, source.as_slice());
}

async fn page_html(uri: &str) -> String {
    let database = seeded_memory_db().await;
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
