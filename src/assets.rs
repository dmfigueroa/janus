use axum::{
    Router,
    extract::{Path, Query},
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::any,
};
use serde::Deserialize;

pub struct EmbeddedAsset {
    pub path: &'static str,
    pub version: &'static str,
    pub etag: &'static str,
    pub url: &'static str,
    pub content_type: &'static str,
    pub bytes: &'static [u8],
}

include!(concat!(env!("OUT_DIR"), "/static_assets.rs"));
include!(concat!(env!("OUT_DIR"), "/pwa_assets.rs"));

pub const MANIFEST_PATH: &str = "/manifest.webmanifest";
pub const SERVICE_WORKER_PATH: &str = "/sw.js";

pub fn static_assets() -> &'static [EmbeddedAsset] {
    EMBEDDED_ASSETS
}
pub fn asset_url(path: &str) -> Option<&'static str> {
    EMBEDDED_ASSETS
        .iter()
        .find(|a| a.path == path)
        .map(|a| a.url)
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct AssetQuery {
    v: Option<String>,
}

pub async fn serve(
    Path(path): Path<String>,
    headers: HeaderMap,
    Query(query): Query<AssetQuery>,
) -> Response {
    let Some(asset) = EMBEDDED_ASSETS.iter().find(|a| a.path == path) else {
        return (StatusCode::NOT_FOUND, "Asset not found").into_response();
    };
    let cc = if query.v.as_deref() == Some(asset.version) {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    crate::http::cached_response(&headers, asset.bytes, asset.etag, asset.content_type, cc)
}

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

pub(crate) fn with_legacy_v2_redirects(router: Router) -> Router {
    let redirect = |path: &str, query: Option<&str>| {
        let loc = query
            .filter(|q| !q.is_empty())
            .map_or_else(|| path.to_owned(), |q| format!("{path}?{q}"));
        (StatusCode::PERMANENT_REDIRECT, [(header::LOCATION, loc)])
    };
    let root = move || any(move |uri: Uri| async move { redirect("/", uri.query()) });
    router.route("/v2", root()).route("/v2/", root()).route(
        "/v2/{*path}",
        any(move |Path(path): Path<String>, uri: Uri| async move {
            let target = if path.is_empty() {
                "/".into()
            } else {
                format!("/{path}")
            };
            redirect(&target, uri.query())
        }),
    )
}
