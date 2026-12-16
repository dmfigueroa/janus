use crate::features::watchlists::addition::WatchlistWriteResult;
use crate::http::{Representation, ResponseFormat};
use askama::Template;
use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use serde_json::json;

#[derive(Template)]
#[template(path = "search-add-alert.html")]
struct SearchAlert<'a> {
    message: &'a str,
}

pub(super) fn add_response(
    format: ResponseFormat,
    result: &WatchlistWriteResult,
    quick_add: bool,
) -> Response {
    let body = json!({
        "success": result.success(),
        "code": result.code(),
        "message": result.message(),
        "affectedCount": result.affected_count(),
    });
    if format.representation() == Representation::Json {
        return vary(format, (json_status(result), Json(body)).into_response());
    }
    if result.success() {
        return vary(format, saved(result.message()));
    }
    if quick_add {
        return vary(
            format,
            crate::http::htmx_notice_response(None, result.message()),
        );
    }
    match (SearchAlert {
        message: result.message(),
    })
    .render()
    {
        Ok(markup) => vary(format, Html(markup).into_response()),
        Err(error) => {
            eprintln!("Search alert render failed: {error}");
            vary(
                format,
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Unable to render search.",
                )
                    .into_response(),
            )
        }
    }
}

pub(super) fn custom_saved_response(message: &str) -> Response {
    let trigger = json!({
        "dialog-close": "#custom-item-dialog",
        "custom-item-created": {},
        "search-added": {"message": message}
    })
    .to_string();
    crate::http::htmx_notice_response(Some(&trigger), message)
}

fn json_status(result: &WatchlistWriteResult) -> StatusCode {
    if result.success() {
        return StatusCode::OK;
    }
    match result.code() {
        "not_found" => StatusCode::NOT_FOUND,
        "provider_unavailable" | "provider_not_configured" => StatusCode::SERVICE_UNAVAILABLE,
        "internal_error" => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::BAD_REQUEST,
    }
}

fn saved(message: &str) -> Response {
    let trigger = json!({
        "dialog-close": "#search-dialog",
        "search-added": {"message": message}
    })
    .to_string();
    crate::http::htmx_notice_response(Some(&trigger), message)
}

pub(super) fn render_status(
    format: ResponseFormat,
    status: StatusCode,
    template: impl Template,
) -> Response {
    match template.render() {
        Ok(markup) => vary(format, (status, Html(markup)).into_response()),
        Err(error) => {
            eprintln!("Search render failed: {error}");
            vary(
                format,
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Unable to render search.",
                )
                    .into_response(),
            )
        }
    }
}

pub(super) fn render(format: ResponseFormat, template: impl Template) -> Response {
    match template.render() {
        Ok(markup) => vary(format, Html(markup).into_response()),
        Err(error) => {
            eprintln!("Search render failed: {error}");
            vary(
                format,
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Unable to render search.",
                )
                    .into_response(),
            )
        }
    }
}

pub(super) fn vary(format: ResponseFormat, mut response: Response) -> Response {
    if let Ok(value) = HeaderValue::from_str(format.vary()) {
        response.headers_mut().insert(header::VARY, value);
    }
    response
}
