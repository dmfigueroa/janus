use crate::features::lineups::{LineupRejection, LineupRejectionCode};
use crate::http::{Representation, ResponseFormat, with_api_vary};
use axum::{
    Json,
    http::{HeaderName, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};

pub(super) const GENERIC_SAVE_ERROR: &str = "Could not save lineup changes. Please try again.";

pub(super) fn trigger_no_content(trigger: Value) -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    if let Ok(value) = HeaderValue::from_str(&trigger.to_string()) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("hx-trigger"), value);
    }
    with_api_vary(response)
}

pub(super) fn json_response(status: StatusCode, body: Value) -> Response {
    with_api_vary((status, Json(body)).into_response())
}

fn rejection_status(code: LineupRejectionCode) -> StatusCode {
    match code {
        LineupRejectionCode::ValidationError => StatusCode::BAD_REQUEST,
        LineupRejectionCode::NotFound => StatusCode::NOT_FOUND,
        LineupRejectionCode::Forbidden => StatusCode::FORBIDDEN,
    }
}

pub(super) fn rejection_json_response(rejection: &LineupRejection) -> Response {
    let mut body = json!({
        "success": false,
        "code": rejection.code.as_str(),
        "message": rejection.message,
    });
    if let Some(field) = rejection.field {
        body["field"] = json!(field.as_str());
    }
    json_response(rejection_status(rejection.code), body)
}

pub(super) fn rejection_json_or_text(
    htmx: bool,
    format: ResponseFormat,
    rejection: LineupRejection,
) -> Response {
    let status = rejection_status(rejection.code);
    if htmx {
        return htmx_error_response(status, &rejection.message);
    }
    if format.representation() == Representation::Html {
        return with_api_vary((status, rejection.message).into_response());
    }
    rejection_json_response(&rejection)
}

pub(super) fn failure_response(
    htmx: bool,
    format: ResponseFormat,
    status: StatusCode,
    message: &str,
) -> Response {
    if htmx {
        return htmx_error_response(status, message);
    }
    if format.representation() == Representation::Html {
        return with_api_vary((status, message.to_owned()).into_response());
    }
    let code = if status == StatusCode::BAD_REQUEST {
        "validation_error"
    } else {
        "internal_error"
    };
    json_response(
        status,
        json!({
            "success": false,
            "code": code,
            "message": message,
        }),
    )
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
