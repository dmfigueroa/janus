use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use tower::ServiceExt;

async fn get(uri: &str) -> axum::response::Response {
    janus_v2::router().oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap()).await.unwrap()
}

#[tokio::test]
async fn representative_assets_carry_their_revalidation_contract() {
    for path in ["app.css", "app.js", "favicon.png"] {
        let asset = janus_v2::static_assets().iter().find(|asset| asset.path == path).expect(path);
        let etag = format!("\"{}\"", asset.version);

        let versioned = get(asset.url).await;
        assert_eq!(versioned.status(), StatusCode::OK, "{}", asset.path);
        assert_eq!(versioned.headers()[header::CONTENT_TYPE], asset.content_type, "{}", asset.path);
        assert_eq!(versioned.headers()[header::CACHE_CONTROL], "public, max-age=31536000, immutable", "{}", asset.path);
        assert_eq!(versioned.headers()[header::ETAG].to_str().unwrap(), etag, "{}", asset.path);

        for uri in [format!("/static/{}", asset.path), format!("/static/{}?v=stale", asset.path)] {
            let revalidated = get(&uri).await;
            assert_eq!(revalidated.status(), StatusCode::OK, "{uri}");
            assert_eq!(revalidated.headers()[header::CACHE_CONTROL], "no-cache", "{uri}");
            assert_eq!(revalidated.headers()[header::ETAG].to_str().unwrap(), etag, "{uri}");

            let not_modified = janus_v2::router()
                .oneshot(Request::builder().uri(&uri).header(header::IF_NONE_MATCH, &etag).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(not_modified.status(), StatusCode::NOT_MODIFIED, "{uri}");
            assert_eq!(not_modified.headers()[header::ETAG].to_str().unwrap(), etag, "{uri}");
            assert!(not_modified.into_body().collect().await.unwrap().to_bytes().is_empty(), "{uri}");
        }
    }
}

#[tokio::test]
async fn html_pages_revalidate_before_reusing_cached_markup() {
    let page = get("/").await;
    assert_eq!(page.status(), StatusCode::OK);
    assert_eq!(page.headers()[header::CACHE_CONTROL], "no-cache");
    let etag = page.headers()[header::ETAG].to_str().unwrap().to_string();

    let revalidated = janus_v2::router()
        .oneshot(Request::builder().uri("/").header(header::IF_NONE_MATCH, &etag).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(revalidated.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(revalidated.headers()[header::ETAG].to_str().unwrap(), etag);
    assert!(revalidated.into_body().collect().await.unwrap().to_bytes().is_empty());

    let liveness = get("/health/live").await;
    assert!(liveness.headers().get(header::CACHE_CONTROL).is_none(), "non-HTML responses keep their own cache policy");
}

#[tokio::test]
async fn router_health_redirects_and_private_assets() {
    let application = janus_v2::router();
    for (path, expected) in
        [("/", StatusCode::OK), ("/health/live", StatusCode::OK), ("/health/ready", StatusCode::SERVICE_UNAVAILABLE)]
    {
        let response =
            application.clone().oneshot(Request::builder().uri(path).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), expected, "{path}");
    }

    for (from, to) in [
        ("/v2", "/"),
        ("/v2/", "/"),
        ("/v2/watchlists", "/watchlists"),
        ("/v2/health/ready", "/health/ready"),
        ("/v2/mcp", "/mcp"),
        ("/v2/watchlists?query=star", "/watchlists?query=star"),
    ] {
        let response =
            application.clone().oneshot(Request::builder().uri(from).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::PERMANENT_REDIRECT, "{from}");
        assert_eq!(response.headers()[header::LOCATION].to_str().unwrap(), to, "{from}");
    }

    for path in ["/static/missing.css", "/static/vendor/README.md"] {
        let response =
            application.clone().oneshot(Request::builder().uri(path).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn mcp_initializes_in_the_web_process_without_product_tools() {
    let response = janus_v2::router().oneshot(
        Request::builder().method("POST").uri("/mcp")
            .header("content-type", "application/json")
            .header("host", "localhost:3001")
            .header("accept", "application/json, text/event-stream")
            .body(Body::from(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"setup-test","version":"1"}}}"#)).unwrap()
    ).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = String::from_utf8(bytes.to_vec()).unwrap();
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("serverInfo"), "{body}");
    assert!(!body.contains("tools"), "{body}");
}

#[tokio::test]
async fn mcp_accepts_public_host_headers_behind_reverse_proxy() {
    let response = janus_v2::router().oneshot(
        Request::builder().method("POST").uri("/mcp")
            .header("content-type", "application/json")
            .header("host", "janus.dmfigueroa.com")
            .header("accept", "application/json, text/event-stream")
            .body(Body::from(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"chatgpt-probe","version":"1"}}}"#)).unwrap()
    ).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = String::from_utf8(bytes.to_vec()).unwrap();
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("serverInfo"), "{body}");
}
