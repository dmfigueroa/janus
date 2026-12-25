use crate::common;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use common::body;
use serde_json::Value;
use tower::ServiceExt;

async fn get(uri: &str) -> axum::response::Response {
    janus_v2::router().oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap()).await.unwrap()
}

#[tokio::test]
async fn manifest_contract_and_revalidation() {
    let response = get(janus_v2::MANIFEST_PATH).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/manifest+json");
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
    let etag = response.headers()[header::ETAG].to_str().unwrap().to_string();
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
        assert!(src.starts_with("/static/icons/icon-") && src.contains("?v="), "{src}");
        let icon_response = get(src).await;
        assert_eq!(icon_response.status(), StatusCode::OK, "{src}");
        assert_eq!(icon_response.headers()[header::CONTENT_TYPE], "image/png");
    }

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
async fn service_worker_scope_precache_and_revalidation() {
    let response = get(janus_v2::SERVICE_WORKER_PATH).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "text/javascript; charset=utf-8");
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
    assert_eq!(response.headers()["service-worker-allowed"], "/");
    let etag = response.headers()[header::ETAG].to_str().unwrap().to_string();
    let worker = body(response).await;
    assert!(worker.contains(&format!("const VERSION = \"{}\";", janus_v2::PWA_VERSION)));
    assert!(worker.contains("const CACHE_PREFIX = \"janus-v2-\";"));
    assert!(worker.contains("const STATIC_PREFIX = \"/static/\";"));
    assert!(worker.contains("cache.addAll(PRECACHE_URLS)"));
    assert!(worker.contains("if (!url.pathname.startsWith(STATIC_PREFIX)) return;"));
    assert!(worker.contains("caches.delete(name)"));
    for asset in janus_v2::static_assets() {
        assert!(worker.contains(&format!("{:?}", asset.url)), "worker must precache {}", asset.path);
    }
    assert!(!worker.contains("/watchlists"), "pages must stay out of the service worker cache");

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
