use crate::common;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use common::{Fixture, body};
use serde_json::Value;
use tower::ServiceExt;

async fn get(uri: &str) -> axum::response::Response {
    janus_v2::router()
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .unwrap()
}

#[tokio::test]
async fn manifest_installs_the_v2_shell_with_v1_identity() {
    let response = get(janus_v2::MANIFEST_PATH).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "application/manifest+json"
    );
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
    let manifest: Value = serde_json::from_str(&body(response).await).unwrap();
    assert_eq!(manifest["short_name"], "Janus");
    assert_eq!(manifest["name"], "Janus");
    assert_eq!(manifest["display"], "standalone");
    assert_eq!(manifest["theme_color"], "#d53f8c");
    assert_eq!(manifest["background_color"], "#141218");
    assert_eq!(manifest["lang"], "en");
    assert_eq!(manifest["start_url"], "/");
    assert_eq!(manifest["scope"], "/");

    let icons = manifest["icons"].as_array().expect("manifest icons");
    assert_eq!(icons.len(), 2);
    for (icon, size) in icons.iter().zip(["192x192", "512x512"]) {
        assert_eq!(icon["sizes"], size);
        assert_eq!(icon["type"], "image/png");
        let src = icon["src"].as_str().expect("icon source");
        assert!(src.starts_with("/static/icons/icon-"), "{src}");
        assert!(src.contains("?v="), "{src} must be content-addressed");
        let response = get(src).await;
        assert_eq!(response.status(), StatusCode::OK, "{src}");
        assert_eq!(response.headers()[header::CONTENT_TYPE], "image/png");
    }
}

#[tokio::test]
async fn manifest_revalidates_instead_of_reusing_cached_bytes() {
    let response = get(janus_v2::MANIFEST_PATH).await;
    let etag = response.headers()[header::ETAG]
        .to_str()
        .unwrap()
        .to_string();
    let revalidated = janus_v2::router()
        .oneshot(
            Request::builder()
                .uri(janus_v2::MANIFEST_PATH)
                .header(header::IF_NONE_MATCH, &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(revalidated.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(revalidated.headers()[header::ETAG].to_str().unwrap(), etag);
    assert!(body(revalidated).await.is_empty());
}

#[tokio::test]
async fn service_worker_keeps_to_the_v2_scope_and_revalidates() {
    let response = get(janus_v2::SERVICE_WORKER_PATH).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/javascript; charset=utf-8"
    );
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
    assert_eq!(response.headers()["service-worker-allowed"], "/");
    let etag = response.headers()[header::ETAG]
        .to_str()
        .unwrap()
        .to_string();
    let worker = body(response).await;
    assert!(
        worker.contains(&format!("const VERSION = \"{}\";", janus_v2::PWA_VERSION)),
        "worker must carry the build version"
    );
    assert!(worker.contains("const CACHE_PREFIX = \"janus-v2-\";"));
    assert!(worker.contains("const STATIC_PREFIX = \"/static/\";"));
    assert!(worker.contains("cache.addAll(PRECACHE_URLS)"));
    assert!(worker.contains("if (!url.pathname.startsWith(STATIC_PREFIX)) return;"));
    assert!(worker.contains("caches.delete(name)"));
    assert!(!worker.contains("navigateFallback"));

    let revalidated = janus_v2::router()
        .oneshot(
            Request::builder()
                .uri(janus_v2::SERVICE_WORKER_PATH)
                .header(header::IF_NONE_MATCH, &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(revalidated.status(), StatusCode::NOT_MODIFIED);
}

#[tokio::test]
async fn service_worker_precaches_exactly_this_builds_static_assets() {
    let worker = body(get(janus_v2::SERVICE_WORKER_PATH).await).await;
    for asset in janus_v2::static_assets() {
        assert!(
            worker.contains(&format!("{:?}", asset.url)),
            "worker must precache {}",
            asset.path
        );
    }
    assert!(
        !worker.contains("/watchlists"),
        "pages must stay out of the service worker cache"
    );
}

#[tokio::test]
async fn shared_layout_links_the_manifest_and_update_prompt() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let response = janus_v2::database_router(database)
        .oneshot(
            Request::builder()
                .uri("/watchlists")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let layout = body(response).await;
    assert!(layout.contains(
        r#"content="width=device-width, initial-scale=1, viewport-fit=cover, interactive-widget=resizes-content""#
    ));
    assert!(!layout.contains("user-scalable=no"));
    assert!(!layout.contains("maximum-scale"));
    assert!(layout.contains(r#"<meta name="color-scheme" content="light dark" />"#));
    assert!(layout.contains(
        r##"<meta name="theme-color" media="(prefers-color-scheme: light)" content="#ffffff" />"##
    ));
    assert!(layout.contains(
        r##"<meta name="theme-color" media="(prefers-color-scheme: dark)" content="#141218" />"##
    ));
    assert!(layout.contains(r#"<link rel="manifest" href="/manifest.webmanifest" />"#));
    assert!(layout.contains(janus_v2::asset_url("favicon.png").unwrap()));
    assert!(janus_v2::asset_url("janus-logo.png").is_none());
    assert!(layout.contains(janus_v2::asset_url("pwa.js").unwrap()));
    assert!(layout.contains(r#"id="pwa-update""#));
    assert!(layout.contains(r#"data-pwa-update"#));
    assert!(layout.contains(">Update</button>"));
}
