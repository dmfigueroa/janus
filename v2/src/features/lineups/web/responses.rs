use crate::features::lineups::{LineupErrorField, LineupRejection, LineupRejectionCode};
use crate::http::{Representation, ResponseFormat, is_htmx_request, with_api_vary};
use askama::Template;
use axum::{
    Json,
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde::Serialize;
use serde_json::Value;

pub(super) const GENERIC_SAVE_ERROR: &str = "Could not save lineup changes. Please try again.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClientKind {
    Htmx,
    HtmlPage,
    JsonApi,
}

impl ClientKind {
    pub(super) fn detect(headers: &HeaderMap, format: ResponseFormat) -> Self {
        if is_htmx_request(headers) {
            Self::Htmx
        } else if format.representation() == Representation::Json {
            Self::JsonApi
        } else {
            Self::HtmlPage
        }
    }
}

pub(crate) struct WebFailure {
    status: StatusCode,
    message: &'static str,
}

impl WebFailure {
    pub(super) const fn not_found() -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            message: "Lineup not found",
        }
    }

    pub(super) fn internal(
        context: &str,
        error: impl std::fmt::Display,
        message: &'static str,
    ) -> Self {
        eprintln!("{context}: {error}");
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message,
        }
    }
}

impl IntoResponse for WebFailure {
    fn into_response(self) -> Response {
        (self.status, self.message).into_response()
    }
}

#[derive(Serialize)]
struct RejectionJson<'a> {
    success: bool,
    code: LineupRejectionCode,
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<LineupErrorField>,
    message: &'a str,
}

#[derive(Serialize)]
struct ErrorJson<'a> {
    success: bool,
    code: &'static str,
    message: &'a str,
}

pub(super) fn render_html<T: Template>(
    template: &T,
    context: &str,
    error_message: &'static str,
) -> Result<Html<String>, WebFailure> {
    template
        .render()
        .map(Html)
        .map_err(|error| WebFailure::internal(context, error, error_message))
}

pub(super) fn render_htmx_fragment<T: Template>(
    template: &T,
    status: StatusCode,
    context: &str,
) -> Response {
    match template.render() {
        Ok(html) => with_api_vary((status, Html(html)).into_response()),
        Err(error) => {
            eprintln!("{context}: {error}");
            htmx_error_response(StatusCode::INTERNAL_SERVER_ERROR, GENERIC_SAVE_ERROR)
        }
    }
}

pub(super) fn trigger_no_content(trigger: Value) -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    if let Ok(value) = HeaderValue::from_str(&trigger.to_string()) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("hx-trigger"), value);
    }
    with_api_vary(response)
}

pub(super) fn json_response(status: StatusCode, body: impl Serialize) -> Response {
    with_api_vary((status, Json(body)).into_response())
}

pub(super) fn rejection_status(code: LineupRejectionCode) -> StatusCode {
    match code {
        LineupRejectionCode::ValidationError => StatusCode::BAD_REQUEST,
        LineupRejectionCode::NotFound => StatusCode::NOT_FOUND,
        LineupRejectionCode::Forbidden => StatusCode::FORBIDDEN,
    }
}

pub(super) fn rejection_json_response(rejection: &LineupRejection) -> Response {
    json_response(
        rejection_status(rejection.code),
        RejectionJson {
            success: false,
            code: rejection.code,
            field: rejection.field,
            message: &rejection.message,
        },
    )
}

pub(super) fn rejection_response(client: ClientKind, rejection: LineupRejection) -> Response {
    let status = rejection_status(rejection.code);
    match client {
        ClientKind::Htmx => htmx_error_response(status, &rejection.message),
        ClientKind::HtmlPage => with_api_vary((status, rejection.message).into_response()),
        ClientKind::JsonApi => rejection_json_response(&rejection),
    }
}

pub(super) fn failure_response(client: ClientKind, status: StatusCode, message: &str) -> Response {
    match client {
        ClientKind::Htmx => htmx_error_response(status, message),
        ClientKind::HtmlPage => with_api_vary((status, message.to_owned()).into_response()),
        ClientKind::JsonApi => json_response(
            status,
            ErrorJson {
                success: false,
                code: if status == StatusCode::BAD_REQUEST {
                    "validation_error"
                } else {
                    "internal_error"
                },
                message,
            },
        ),
    }
}

pub(super) fn htmx_error_response(status: StatusCode, message: &str) -> Response {
    let mut response = (status, message.to_owned()).into_response();
    if let Ok(value) = HeaderValue::from_str(message) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("x-janus-message"), value);
    }
    with_api_vary(response)
}
