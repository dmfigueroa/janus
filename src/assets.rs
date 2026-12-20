//! Content-addressed static assets embedded into the binary at build time.
use axum::{
    extract::{Path, Query},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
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

pub fn static_assets() -> &'static [EmbeddedAsset] {
    EMBEDDED_ASSETS
}

pub fn asset_url(path: &str) -> Option<&'static str> {
    EMBEDDED_ASSETS
        .iter()
        .find(|asset| asset.path == path)
        .map(|asset| asset.url)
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
    let Some(asset) = EMBEDDED_ASSETS.iter().find(|asset| asset.path == path) else {
        return (StatusCode::NOT_FOUND, "Asset not found").into_response();
    };
    let cache_control = if query.v.as_deref() == Some(asset.version) {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    crate::http::cached_response(
        &headers,
        asset.bytes,
        asset.etag,
        asset.content_type,
        cache_control,
    )
}
