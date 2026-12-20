use axum::{
    Router,
    extract::Path,
    http::{StatusCode, Uri, header},
    routing::any,
};

pub(crate) fn with_legacy_v2_redirects(router: Router) -> Router {
    router
        .route(
            "/v2",
            any(|uri: Uri| async move { redirect("/", uri.query()) }),
        )
        .route(
            "/v2/",
            any(|uri: Uri| async move { redirect("/", uri.query()) }),
        )
        .route(
            "/v2/{*path}",
            any(|Path(path): Path<String>, uri: Uri| async move {
                let target = if path.is_empty() {
                    "/".to_owned()
                } else {
                    format!("/{path}")
                };
                redirect(&target, uri.query())
            }),
        )
}

fn redirect(path: &str, query: Option<&str>) -> (StatusCode, [(header::HeaderName, String); 1]) {
    let location = match query.filter(|query| !query.is_empty()) {
        Some(query) => format!("{path}?{query}"),
        None => path.to_owned(),
    };
    (
        StatusCode::PERMANENT_REDIRECT,
        [(header::LOCATION, location)],
    )
}
