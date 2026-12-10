use super::super::format::format_count;
use crate::http::{Representation, ResponseFormat};
use askama::Template;
use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fmt::Write;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Destination {
    pub(super) id: i64,
    pub(super) name: String,
    pub(super) total_items: usize,
    pub(super) custom: bool,
}

impl Destination {
    fn total_items_label(&self) -> String {
        format_count(self.total_items)
    }

    fn is_selected(&self, selected_id: &Option<i64>) -> bool {
        *selected_id == Some(self.id)
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct MoveQuery {
    pub(super) q: String,
    pub(super) destination_watchlist_id: Option<i64>,
}

#[derive(Template)]
#[template(path = "item-move-options.html")]
pub(super) struct MoveOptions<'a> {
    pub(super) query: &'a str,
    pub(super) selected_id: Option<i64>,
    pub(super) destinations: &'a [Destination],
}

#[derive(Template, Serialize)]
#[template(path = "item-move-form.html")]
#[serde(rename_all = "camelCase")]
pub(super) struct MoveForm {
    pub(super) action: String,
    pub(super) title: &'static str,
    pub(super) description: &'static str,
    pub(super) item_title: String,
    pub(super) media: &'static str,
    pub(super) poster: String,
    pub(super) destinations: Vec<Destination>,
    #[serde(skip)]
    pub(super) query: String,
    #[serde(skip)]
    pub(super) selected_id: Option<i64>,
}

#[derive(Template)]
#[template(path = "item-move-error.html")]
pub(super) struct MoveError<'a> {
    pub(super) message: &'a str,
}

pub(super) fn ascii_json(json: &str) -> String {
    let mut escaped = String::with_capacity(json.len());
    for unit in json.encode_utf16() {
        if let Ok(ascii @ 0..=127) = u8::try_from(unit) {
            escaped.push(char::from(ascii));
        } else {
            let _ = write!(escaped, "\\u{unit:04x}");
        }
    }
    escaped
}

pub(super) fn render_status(
    format: ResponseFormat,
    status: StatusCode,
    template: impl Template,
) -> Response {
    match template.render() {
        Ok(markup) => (status, Html(markup)).into_response(),
        Err(error) => internal_error(format, &error),
    }
}

pub(super) fn internal_error(format: ResponseFormat, failure: &impl std::fmt::Display) -> Response {
    eprintln!("Watchlist move request failed: {failure}");
    error(
        format,
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal_error",
        "Unable to move watchlist items. Please try again.",
    )
}

pub(super) fn error(
    format: ResponseFormat,
    status: StatusCode,
    code: &str,
    message: &str,
) -> Response {
    let response = match format.representation() {
        Representation::Json => (
            status,
            Json(json!({ "success": false, "code": code, "message": message })),
        )
            .into_response(),
        _ => (status, message.to_owned()).into_response(),
    };
    vary(format, response)
}

pub(super) fn vary(format: ResponseFormat, mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::VARY, HeaderValue::from_static(format.vary()));
    response
}
