use crate::features::lineups::{
    LineupReference, LineupRejection, LineupRejectionCode, SystemLineupKey,
};
use crate::http::{Representation, ResponseFormat, is_htmx_request, with_api_vary};
use askama::Template;
use axum::{
    Json,
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub(super) const GENERIC_SAVE_ERROR: &str = "Could not save lineup changes. Please try again.";

#[derive(Clone, Copy, PartialEq, Eq)]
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

pub(crate) struct WebFailure(StatusCode, &'static str);

impl WebFailure {
    pub(super) const fn not_found() -> Self {
        Self(StatusCode::NOT_FOUND, "Lineup not found")
    }
    pub(super) fn internal(
        context: &str,
        error: impl std::fmt::Display,
        message: &'static str,
    ) -> Self {
        eprintln!("{context}: {error}");
        Self(StatusCode::INTERNAL_SERVER_ERROR, message)
    }
}

impl IntoResponse for WebFailure {
    fn into_response(self) -> Response {
        (self.0, self.1).into_response()
    }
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
    let mut body =
        json!({ "success": false, "code": rejection.code, "message": rejection.message });
    if let Some(field) = rejection.field {
        body["field"] = json!(field);
    }
    json_response(rejection_status(rejection.code), body)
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
            json!({
                "success": false,
                "code": if status == StatusCode::BAD_REQUEST { "validation_error" } else { "internal_error" },
                "message": message,
            }),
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

pub(super) fn is_json_content_type(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(';')
                .next()
                .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/json"))
        })
}

pub(super) fn parse_form_bool(value: &str) -> Option<bool> {
    match value {
        "true" | "1" | "on" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

pub(super) fn parse_positive_id(raw: &str) -> Option<i64> {
    raw.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| raw.parse::<i64>().ok().filter(|&id| id > 0))
        .flatten()
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum ReferenceInput {
    Token(String),
    Tagged(TaggedReference),
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(super) enum TaggedReference {
    System { key: SystemLineupKey },
    Custom { id: i64 },
}

impl TryFrom<ReferenceInput> for LineupReference {
    type Error = &'static str;
    fn try_from(input: ReferenceInput) -> Result<Self, Self::Error> {
        match input {
            ReferenceInput::Token(token) => token.parse(),
            ReferenceInput::Tagged(TaggedReference::System { key }) => Ok(Self::System(key)),
            ReferenceInput::Tagged(TaggedReference::Custom { id }) if id > 0 => {
                Ok(Self::Custom(id))
            }
            ReferenceInput::Tagged(TaggedReference::Custom { .. }) => {
                Err("Invalid lineup reference.")
            }
        }
    }
}

pub(super) fn parse_enable(
    headers: &HeaderMap,
    body: &axum::body::Bytes,
) -> Result<(LineupReference, bool), &'static str> {
    if is_json_content_type(headers) {
        #[derive(Deserialize)]
        struct Body {
            reference: ReferenceInput,
            enabled: bool,
        }
        let payload: Body = serde_json::from_slice(body).map_err(|_| "Invalid JSON payload.")?;
        return Ok((
            LineupReference::try_from(payload.reference)?,
            payload.enabled,
        ));
    }
    let (mut reference, mut enabled) = (None, None);
    for (key, value) in form_urlencoded::parse(body) {
        match key.as_ref() {
            "reference" => reference = value.parse().ok(),
            "enabled" => enabled = parse_form_bool(&value),
            _ => {}
        }
    }
    Ok((
        reference.ok_or("Invalid lineup reference.")?,
        enabled.ok_or("Invalid enabled state.")?,
    ))
}

pub(super) fn parse_reorder(
    headers: &HeaderMap,
    body: &axum::body::Bytes,
) -> Result<(Vec<LineupReference>, Option<String>), &'static str> {
    if is_json_content_type(headers) {
        #[derive(Deserialize)]
        struct Body {
            #[serde(alias = "lineups")]
            references: Vec<ReferenceInput>,
        }
        let payload: Body = serde_json::from_slice(body).map_err(|_| "Invalid JSON payload.")?;
        return Ok((
            payload
                .references
                .into_iter()
                .map(LineupReference::try_from)
                .collect::<Result<Vec<_>, _>>()?,
            None,
        ));
    }
    let (mut references, mut moved) = (Vec::new(), None);
    for (key, value) in form_urlencoded::parse(body) {
        match key.as_ref() {
            "reference" => references.push(value.parse()?),
            "references" => {
                for token in value.split(',').filter(|p| !p.trim().is_empty()) {
                    references.push(token.parse()?);
                }
            }
            "moved" if !value.trim().is_empty() => moved = Some(value.into_owned()),
            _ => {}
        }
    }
    Ok((references, moved))
}
