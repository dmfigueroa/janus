//! Browser-ready install and update assets derived from the embedded build.
use axum::{
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};

include!(concat!(env!("OUT_DIR"), "/pwa_assets.rs"));

/// Stable manifest URL referenced by the shared layout.
pub const MANIFEST_PATH: &str = "/v2/manifest.webmanifest";
/// Stable worker URL registered under the `/v2/` scope.
pub const SERVICE_WORKER_PATH: &str = "/v2/sw.js";

const MANIFEST_CONTENT_TYPE: &str = "application/manifest+json";
const SERVICE_WORKER_CONTENT_TYPE: &str = "text/javascript; charset=utf-8";
const NO_CACHE: &str = "no-cache";

/// Serve the manifest with revalidation so an installed app picks up icon changes.
pub async fn manifest(headers: HeaderMap) -> Response {
    serve(
        &headers,
        MANIFEST_BODY,
        MANIFEST_BODY_ETAG,
        MANIFEST_CONTENT_TYPE,
    )
}

/// Serve the worker byte-for-byte from this build so updates change its version.
pub async fn service_worker(headers: HeaderMap) -> Response {
    let mut response = serve(
        &headers,
        SERVICE_WORKER_BODY,
        SERVICE_WORKER_BODY_ETAG,
        SERVICE_WORKER_CONTENT_TYPE,
    );
    response.headers_mut().insert(
        header::HeaderName::from_static("service-worker-allowed"),
        HeaderValue::from_static("/v2/"),
    );
    response
}

fn serve(
    headers: &HeaderMap,
    body: &'static str,
    etag: &'static str,
    content_type: &'static str,
) -> Response {
    let not_modified = crate::http::if_none_match_matches(headers.get(header::IF_NONE_MATCH), etag);
    let status = if not_modified {
        StatusCode::NOT_MODIFIED
    } else {
        StatusCode::OK
    };
    let mut response = if not_modified {
        status.into_response()
    } else {
        (status, body).into_response()
    };
    let headers = response.headers_mut();
    headers.insert(
        header::ETAG,
        HeaderValue::from_str(etag).expect("a quoted hash is a valid header value"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(NO_CACHE));
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    response
}
