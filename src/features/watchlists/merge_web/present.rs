//! Rendered merge confirmation and the JSON envelope for the same inputs.

use super::super::ItemOrderMode;
use super::super::choices::CountedWatchlist;
use super::super::format::{MAX_WATCHLIST_NAME_CHARS, format_count};
use crate::features::watchlists::merge::{MergeInput, MergeInputTarget};
use crate::http::{Representation, ResponseFormat, with_api_vary};
use askama::Template;
use axum::{
    Json,
    http::{HeaderName, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde::Serialize;

pub(super) const NAME_MESSAGE: &str = "Please enter a name for the new watchlist";
const NAME_TOO_LONG_MESSAGE: &str = "Watchlist name must be 120 characters or fewer";
pub(super) const TARGET_MESSAGE: &str = "Please select a target watchlist";
pub(super) const SOURCES_MESSAGE: &str = "At least one source watchlist must be selected";
pub(super) const FAILED_MESSAGE: &str = "Failed to merge watchlists";
const SUCCESS_NOTICE: &str = "Watchlists merged successfully";
const MERGED_MESSAGE: &str = "Watchlists merged.";
const REFRESH_TRIGGER: &str = r#"{"watchlist-saved":{"mode":"merge"}}"#;
const FINISHED_TRIGGER: &str = r##"{"dialog-close":"#watchlist-merge-dialog","merge-finished":true,"watchlist-saved":{"mode":"merge"}}"##;

#[derive(Clone)]
pub(super) struct MergeRow {
    id: i64,
    name: String,
    order_mode: &'static str,
    order_label: &'static str,
    item_count_label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MergeDestinationMode {
    New,
    Existing,
}

struct MergeForm {
    rows: Vec<MergeRow>,
    count: usize,
    custom: bool,
    destination: MergeDestinationMode,
    new_name: String,
    target_id: i64,
    error: Option<String>,
}

impl MergeForm {
    fn mode_new(&self) -> bool {
        self.destination == MergeDestinationMode::New
    }

    fn mode_existing(&self) -> bool {
        self.destination == MergeDestinationMode::Existing
    }
}

#[derive(Template)]
#[template(path = "watchlist-merge-form.html")]
struct MergeFormTemplate<'a> {
    form: &'a MergeForm,
}

#[derive(Template)]
#[template(path = "watchlist-merge-shell.html")]
struct MergeShell;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DialogItem<'a> {
    id: i64,
    name: &'a str,
    item_order_mode: &'a str,
}

#[derive(Serialize)]
struct DialogJson<'a> {
    watchlists: Vec<DialogItem<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MergeJson {
    success: bool,
    code: &'static str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    target_watchlist_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    deleted_source_watchlist_ids: Option<Vec<i64>>,
}

pub(super) struct Listed {
    pub(super) rows: Vec<MergeRow>,
    pub(super) missing: bool,
}

#[derive(Clone)]
pub(super) struct Draft {
    pub(super) sources: Vec<i64>,
    destination: MergeDestinationMode,
    new_name: String,
    target_id: i64,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            sources: Vec::new(),
            destination: MergeDestinationMode::New,
            new_name: String::new(),
            target_id: 0,
        }
    }
}

impl Draft {
    pub(super) fn new(
        sources: Vec<i64>,
        destination: MergeDestinationMode,
        new_name: String,
        target_id: i64,
    ) -> Self {
        Self {
            sources,
            destination,
            new_name,
            target_id,
        }
    }

    pub(super) fn web_error(&self) -> Option<&'static str> {
        match self.destination {
            MergeDestinationMode::New if self.new_name.trim().is_empty() => Some(NAME_MESSAGE),
            MergeDestinationMode::New
                if self.new_name.trim().chars().count() > MAX_WATCHLIST_NAME_CHARS =>
            {
                Some(NAME_TOO_LONG_MESSAGE)
            }
            MergeDestinationMode::Existing if self.target_id <= 0 => Some(TARGET_MESSAGE),
            MergeDestinationMode::New | MergeDestinationMode::Existing => None,
        }
    }

    pub(super) fn input(&self) -> MergeInput {
        let target = match self.destination {
            MergeDestinationMode::New => MergeInputTarget::New(self.new_name.clone()),
            MergeDestinationMode::Existing => MergeInputTarget::Existing(self.target_id),
        };
        MergeInput {
            source_watchlist_ids: self.sources.clone(),
            target,
        }
    }
}

pub(super) fn destination_from_mode(mode: &str) -> MergeDestinationMode {
    if mode == "existing" {
        MergeDestinationMode::Existing
    } else {
        MergeDestinationMode::New
    }
}

pub(super) fn row_from(counted: &CountedWatchlist) -> MergeRow {
    let custom = counted.watchlist.item_order_mode == ItemOrderMode::Custom;
    let total = counted.total_items;
    MergeRow {
        id: counted.watchlist.id,
        name: counted.watchlist.name.clone(),
        order_mode: counted.watchlist.item_order_mode.as_str(),
        order_label: if custom {
            "Custom order"
        } else {
            "Release order"
        },
        item_count_label: format!(
            "{} item{}",
            format_count(total),
            if total == 1 { "" } else { "s" }
        ),
    }
}

pub(super) fn refuse(
    format: ResponseFormat,
    listed: &Listed,
    draft: Draft,
    status: StatusCode,
    code: &'static str,
    message: &str,
) -> Response {
    if format.representation() == Representation::Json {
        return json_error(status, code, message);
    }
    let trigger = (code == "not_found").then_some(REFRESH_TRIGGER);
    form_html(listed, &draft, Some(message.to_owned()), trigger)
}

pub(super) fn merged(format: ResponseFormat, target_id: i64, deleted: Vec<i64>) -> Response {
    if format.representation() == Representation::Json {
        return json_body(
            StatusCode::OK,
            "merged",
            MERGED_MESSAGE,
            Some(target_id),
            Some(deleted),
        );
    }
    let Ok(shell) = MergeShell.render() else {
        return internal_html("merge shell");
    };
    let notice = match crate::http::render_notification_oob(SUCCESS_NOTICE, None) {
        Ok(notice) => notice,
        Err(error) => return internal(format, error),
    };
    html_response(StatusCode::OK, shell + &notice, Some(FINISHED_TRIGGER))
}

pub(super) fn dialog_json(listed: &Listed) -> Response {
    let watchlists = listed
        .rows
        .iter()
        .map(|row| DialogItem {
            id: row.id,
            name: &row.name,
            item_order_mode: row.order_mode,
        })
        .collect();
    with_api_vary((StatusCode::OK, Json(DialogJson { watchlists })).into_response())
}

pub(super) fn form_html(
    listed: &Listed,
    draft: &Draft,
    error: Option<String>,
    trigger: Option<&str>,
) -> Response {
    let form = form_from(listed, draft, error);
    match (MergeFormTemplate { form: &form }).render() {
        Ok(html) => html_response(StatusCode::OK, html, trigger),
        Err(error) => internal_html(error),
    }
}

pub(super) fn internal(format: ResponseFormat, error: impl std::fmt::Display) -> Response {
    eprintln!("Watchlist merge dialog failed: {error}");
    if format.representation() == Representation::Json {
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            FAILED_MESSAGE,
        );
    }
    internal_html(error)
}

fn form_from(listed: &Listed, draft: &Draft, error: Option<String>) -> MergeForm {
    MergeForm {
        count: listed.rows.len(),
        custom: listed.rows.iter().any(|row| row.order_mode == "custom"),
        destination: draft.destination,
        rows: listed.rows.clone(),
        new_name: draft.new_name.clone(),
        target_id: draft.target_id,
        error,
    }
}

fn json_error(status: StatusCode, code: &'static str, message: &str) -> Response {
    json_body(status, code, message, None, None)
}

fn json_body(
    status: StatusCode,
    code: &'static str,
    message: &str,
    target_id: Option<i64>,
    deleted: Option<Vec<i64>>,
) -> Response {
    with_api_vary(
        (
            status,
            Json(MergeJson {
                success: code == "merged",
                code,
                message: message.to_owned(),
                target_watchlist_id: target_id,
                deleted_source_watchlist_ids: deleted,
            }),
        )
            .into_response(),
    )
}

fn html_response(status: StatusCode, html: String, trigger: Option<&str>) -> Response {
    let mut response = (status, Html(html)).into_response();
    if let Some(trigger) = trigger
        && let Ok(value) = HeaderValue::from_str(trigger)
    {
        response
            .headers_mut()
            .insert(HeaderName::from_static("hx-trigger"), value);
    }
    with_api_vary(response)
}

fn internal_html(error: impl std::fmt::Display) -> Response {
    eprintln!("Watchlist merge render failed: {error}");
    with_api_vary((StatusCode::INTERNAL_SERVER_ERROR, FAILED_MESSAGE).into_response())
}
