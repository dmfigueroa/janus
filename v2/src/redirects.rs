//! Permanent redirects preserving legacy `/v2` bookmarks and PWA installs.
use axum::{
    Router,
    extract::Path,
    http::{StatusCode, Uri, header},
    routing::any,
};

pub(crate) fn with_legacy_v2_redirects(router: Router) -> Router {
    router
        .route("/v2", any(legacy_v2_root))
        .route("/v2/", any(legacy_v2_root))
        .route("/v2/{*path}", any(legacy_v2_path))
}

async fn legacy_v2_root(uri: Uri) -> (StatusCode, [(header::HeaderName, String); 1]) {
    redirect_legacy("/", uri.query())
}

async fn legacy_v2_path(
    Path(path): Path<String>,
    uri: Uri,
) -> (StatusCode, [(header::HeaderName, String); 1]) {
    let target = if path.is_empty() {
        "/".to_owned()
    } else {
        format!("/{path}")
    };
    redirect_legacy(&target, uri.query())
}

fn redirect_legacy(
    path: &str,
    query: Option<&str>,
) -> (StatusCode, [(header::HeaderName, String); 1]) {
    let location = match query {
        Some(query) if !query.is_empty() => format!("{path}?{query}"),
        _ => path.to_owned(),
    };
    (
        StatusCode::PERMANENT_REDIRECT,
        [(header::LOCATION, location)],
    )
}
