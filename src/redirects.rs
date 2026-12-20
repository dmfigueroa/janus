use axum::{
    Router,
    extract::Path,
    http::{StatusCode, Uri, header},
    routing::any,
};

pub(crate) fn with_legacy_v2_redirects(router: Router) -> Router {
    let root = || any(|uri: Uri| async move { redirect("/", uri.query()) });
    router.route("/v2", root()).route("/v2/", root()).route(
        "/v2/{*path}",
        any(|Path(path): Path<String>, uri: Uri| async move {
            let target = if path.is_empty() {
                "/".into()
            } else {
                format!("/{path}")
            };
            redirect(&target, uri.query())
        }),
    )
}

fn redirect(path: &str, query: Option<&str>) -> (StatusCode, [(header::HeaderName, String); 1]) {
    let location = query
        .filter(|query| !query.is_empty())
        .map_or_else(|| path.to_owned(), |query| format!("{path}?{query}"));
    (
        StatusCode::PERMANENT_REDIRECT,
        [(header::LOCATION, location)],
    )
}
