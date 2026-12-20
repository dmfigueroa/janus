use axum::{
    http::{HeaderMap, HeaderValue, header},
    response::Response,
};

include!(concat!(env!("OUT_DIR"), "/pwa_assets.rs"));

pub const MANIFEST_PATH: &str = "/manifest.webmanifest";
pub const SERVICE_WORKER_PATH: &str = "/sw.js";

pub async fn manifest(headers: HeaderMap) -> Response {
    crate::http::cached_response(
        &headers,
        MANIFEST_BODY.as_bytes(),
        MANIFEST_BODY_ETAG,
        "application/manifest+json",
        "no-cache",
    )
}

pub async fn service_worker(headers: HeaderMap) -> Response {
    let mut response = crate::http::cached_response(
        &headers,
        SERVICE_WORKER_BODY.as_bytes(),
        SERVICE_WORKER_BODY_ETAG,
        "text/javascript; charset=utf-8",
        "no-cache",
    );
    response.headers_mut().insert(
        header::HeaderName::from_static("service-worker-allowed"),
        HeaderValue::from_static("/"),
    );
    response
}
