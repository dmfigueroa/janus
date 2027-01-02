use crate::common;

use axum::{body::Body, http::Request};
use common::{body, seeded_memory_db};
use tower::ServiceExt;

const ENTRY_ASSET_PATHS: &[&str] = &[
    "app.css",
    "view-transitions.css",
    "app.js",
    "page-events.js",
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

#[tokio::test]
async fn pages_expose_skip_link_main_landmark_and_ordered_headings() {
    for route in ["/", "/watchlists", "/watchlists/41", "/watchlists/42", "/rotations", "/search"] {
        let html = page_html(route).await;
        assert!(
            html.contains(r##"<a class="skip-link" href="#main-content">Skip to main content</a>"##),
            "{route} missing skip link"
        );
        assert!(html.contains(r#"<main id="main-content""#), "{route} missing #main-content landmark");

        let main = html
            .split_once("<main ")
            .and_then(|(_, rest)| rest.split_once("</main>"))
            .map(|(inside, _)| inside)
            .expect("main region");
        let levels = heading_levels(main);
        assert_eq!(
            levels.iter().filter(|&&level| level == 1).count(),
            1,
            "{route} expected exactly one <h1>, got {levels:?}"
        );
        for window in levels.windows(2) {
            assert!(
                window[1] <= window[0] + 1,
                "{route} skipped heading level from h{} to h{} ({levels:?})",
                window[0],
                window[1]
            );
        }
    }

    let search = page_html("/search").await;
    assert!(search.contains(r#"<nav class="search-tabs" aria-label="Media type">"#));
    assert!(search.contains(r#"aria-current="page""#));
    assert!(!search.contains(r#"role="tablist""#));
}

fn heading_levels(html: &str) -> Vec<u8> {
    let mut levels = Vec::new();
    let bytes = html.as_bytes();
    let mut index = 0;
    while index + 3 < bytes.len() {
        if bytes[index] == b'<'
            && matches!(bytes[index + 1], b'h' | b'H')
            && (b'1'..=b'6').contains(&bytes[index + 2])
            && matches!(bytes[index + 3], b'>' | b' ' | b'\t' | b'\n' | b'\r')
        {
            levels.push(bytes[index + 2] - b'0');
        }
        index += 1;
    }
    levels
}

async fn page_html(uri: &str) -> String {
    let database = seeded_memory_db().await;
    let response = janus_v2::database_router(database)
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    body(response).await
}
