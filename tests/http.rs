use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use sha2::{Digest, Sha256};
use tower::ServiceExt;

#[test]
fn embedded_assets_are_versioned_by_their_bytes() {
    let assets = janus_v2::static_assets();
    assert!(!assets.is_empty());
    for asset in assets {
        let digest = Sha256::digest(asset.bytes);
        let version: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(asset.version, version, "{}", asset.path);
        assert_eq!(asset.etag, format!("\"{version}\""), "{}", asset.path);
        assert_eq!(asset.url, format!("/static/{}?v={version}", asset.path));
    }
}

#[test]
fn render_version_incorporates_server_sources_beyond_pwa_assets() {
    assert_eq!(janus_v2::RENDER_VERSION.len(), 64);
    assert!(
        janus_v2::RENDER_VERSION
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    );
    assert_ne!(janus_v2::RENDER_VERSION, janus_v2::PWA_VERSION);
}

async fn get(uri: &str) -> axum::response::Response {
    janus_v2::router()
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .unwrap()
}

#[tokio::test]
async fn every_asset_carries_its_revalidation_contract() {
    for asset in janus_v2::static_assets() {
        let etag = format!("\"{}\"", asset.version);

        let versioned = get(asset.url).await;
        assert_eq!(versioned.status(), StatusCode::OK, "{}", asset.path);
        assert_eq!(
            versioned.headers()[header::CONTENT_TYPE],
            asset.content_type,
            "{}",
            asset.path
        );
        assert_eq!(
            versioned.headers()[header::CACHE_CONTROL],
            "public, max-age=31536000, immutable",
            "{}",
            asset.path
        );
        assert_eq!(
            versioned.headers()[header::ETAG].to_str().unwrap(),
            etag,
            "{}",
            asset.path
        );

        for uri in [
            format!("/static/{}", asset.path),
            format!("/static/{}?v=stale", asset.path),
        ] {
            let revalidated = get(&uri).await;
            assert_eq!(revalidated.status(), StatusCode::OK, "{uri}");
            assert_eq!(
                revalidated.headers()[header::CACHE_CONTROL],
                "no-cache",
                "{uri}"
            );
            assert_eq!(
                revalidated.headers()[header::ETAG].to_str().unwrap(),
                etag,
                "{uri}"
            );

            let not_modified = janus_v2::router()
                .oneshot(
                    Request::builder()
                        .uri(&uri)
                        .header(header::IF_NONE_MATCH, &etag)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(not_modified.status(), StatusCode::NOT_MODIFIED, "{uri}");
            assert_eq!(
                not_modified.headers()[header::ETAG].to_str().unwrap(),
                etag,
                "{uri}"
            );
            assert!(
                not_modified
                    .into_body()
                    .collect()
                    .await
                    .unwrap()
                    .to_bytes()
                    .is_empty(),
                "{uri}"
            );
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
        .oneshot(
            Request::builder()
                .uri("/")
                .header(header::IF_NONE_MATCH, &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(revalidated.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(revalidated.headers()[header::ETAG].to_str().unwrap(), etag);
    assert!(
        revalidated
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .is_empty()
    );

    let liveness = get("/health/live").await;
    assert!(
        liveness.headers().get(header::CACHE_CONTROL).is_none(),
        "non-HTML responses keep their own cache policy"
    );
}

#[tokio::test]
async fn smoke_is_live_but_database_readiness_is_unavailable() {
    let application = janus_v2::router();
    for (path, expected) in [
        ("/", StatusCode::OK),
        ("/health/live", StatusCode::OK),
        ("/health/ready", StatusCode::SERVICE_UNAVAILABLE),
    ] {
        let response = application
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), expected);
    }
}

#[tokio::test]
async fn legacy_v2_prefix_redirects_to_root_paths() {
    let application = janus_v2::router();
    for (from, to) in [
        ("/v2", "/"),
        ("/v2/", "/"),
        ("/v2/watchlists", "/watchlists"),
        ("/v2/health/ready", "/health/ready"),
        ("/v2/mcp", "/mcp"),
        ("/v2/watchlists?query=star", "/watchlists?query=star"),
    ] {
        let response = application
            .clone()
            .oneshot(Request::builder().uri(from).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::PERMANENT_REDIRECT, "{from}");
        assert_eq!(
            response.headers()[header::LOCATION].to_str().unwrap(),
            to,
            "{from}"
        );
    }
}

#[tokio::test]
async fn pages_reference_the_content_addressed_assets() {
    let response = janus_v2::router()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let body = String::from_utf8(body.to_vec()).unwrap();
    for (attribute, path) in [("href", "app.css"), ("src", "app.js")] {
        let url = janus_v2::asset_url(path).unwrap();
        assert!(
            body.contains(&format!("{attribute}=\"{url}\"")),
            "{path} missing from {body}"
        );
    }
}

#[tokio::test]
async fn unknown_and_private_assets_are_not_found() {
    for path in ["/static/missing.css", "/static/vendor/README.md"] {
        let response = janus_v2::router()
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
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

fn decode_brotli(bytes: &[u8]) -> String {
    use std::io::Read as _;
    let mut output = String::new();
    brotli::Decompressor::new(bytes, 4096)
        .read_to_string(&mut output)
        .unwrap();
    output
}

fn decode_gzip(bytes: &[u8]) -> String {
    use std::io::Read as _;
    let mut output = String::new();
    flate2::read::GzDecoder::new(bytes)
        .read_to_string(&mut output)
        .unwrap();
    output
}

#[tokio::test]
async fn router_negotiates_brotli_gzip_and_identity_compression() {
    let raw_response = get("/").await;
    assert!(
        raw_response
            .headers()
            .get(header::CONTENT_ENCODING)
            .is_none()
    );
    let raw_bytes = raw_response.into_body().collect().await.unwrap().to_bytes();
    let raw_html = String::from_utf8(raw_bytes.to_vec()).unwrap();

    let br_response = janus_v2::router()
        .oneshot(
            Request::builder()
                .uri("/")
                .header(header::ACCEPT_ENCODING, "br, gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(br_response.status(), StatusCode::OK);
    assert_eq!(br_response.headers()[header::CONTENT_ENCODING], "br");
    assert!(
        br_response
            .headers()
            .get_all(header::VARY)
            .iter()
            .any(|value| value
                .to_str()
                .unwrap()
                .eq_ignore_ascii_case("accept-encoding"))
    );
    let br_bytes = br_response.into_body().collect().await.unwrap().to_bytes();
    assert!(br_bytes.len() < raw_bytes.len());
    assert_eq!(decode_brotli(&br_bytes), raw_html);

    let gzip_response = janus_v2::router()
        .oneshot(
            Request::builder()
                .uri("/")
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(gzip_response.status(), StatusCode::OK);
    assert_eq!(gzip_response.headers()[header::CONTENT_ENCODING], "gzip");
    let gzip_bytes = gzip_response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes();
    assert!(gzip_bytes.len() < raw_bytes.len());
    assert_eq!(decode_gzip(&gzip_bytes), raw_html);
}
