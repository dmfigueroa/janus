//! Rendered merge confirmation and the JSON envelope for the same inputs.

use super::super::format::{MAX_WATCHLIST_NAME_CHARS, format_count};
use super::super::{ItemOrderMode, WatchlistSummary};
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
const FINISHED_TRIGGER: &str = r#"{"merge-finished":true,"watchlist-saved":{"mode":"merge"}}"#;

#[derive(Clone)]
pub(super) struct MergeRow {
    id: i64,
    name: String,
    order_mode: &'static str,
    order_label: &'static str,
    item_count_label: String,
}

struct MergeForm {
    rows: Vec<MergeRow>,
    count: usize,
    custom: bool,
    mode_new: bool,
    mode_existing: bool,
    new_name: String,
    target_id: i64,
    error: Option<String>,
    note: String,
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
    mode_new: bool,
    new_name: String,
    target_id: i64,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            sources: Vec::new(),
            mode_new: true,
            new_name: String::new(),
            target_id: 0,
        }
    }
}

impl Draft {
    pub(super) fn new(sources: Vec<i64>, existing: bool, new_name: String, target_id: i64) -> Self {
        Self {
            sources,
            mode_new: !existing,
            new_name,
            target_id,
        }
    }

    pub(super) fn web_error(&self) -> Option<&'static str> {
        if self.mode_new && self.new_name.trim().is_empty() {
            return Some(NAME_MESSAGE);
        }
        if self.mode_new && self.new_name.trim().chars().count() > MAX_WATCHLIST_NAME_CHARS {
            return Some(NAME_TOO_LONG_MESSAGE);
        }
        if !self.mode_new && self.target_id <= 0 {
            return Some(TARGET_MESSAGE);
        }
        None
    }

    pub(super) fn input(&self) -> MergeInput {
        let target = if self.mode_new {
            MergeInputTarget::New(self.new_name.clone())
        } else {
            MergeInputTarget::Existing(self.target_id)
        };
        MergeInput {
            source_watchlist_ids: self.sources.clone(),
            target,
        }
    }
}

pub(super) fn row_from(summary: &WatchlistSummary) -> MergeRow {
    let custom = summary.watchlist.item_order_mode == ItemOrderMode::Custom;
    let total = summary.stats.total_items;
    MergeRow {
        id: summary.watchlist.id,
        name: summary.watchlist.name.clone(),
        order_mode: summary.watchlist.item_order_mode.as_str(),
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
    let notice = format!(
        r#"<div id="notification" class="notification" role="status" aria-live="polite" data-dismiss-ms="5000" hx-swap-oob="outerHTML"><span class="notification-message">{SUCCESS_NOTICE}</span></div>"#
    );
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
    let target_name = listed
        .rows
        .iter()
        .find(|row| row.id == draft.target_id)
        .map(|row| row.name.as_str())
        .unwrap_or("");
    MergeForm {
        count: listed.rows.len(),
        custom: listed.rows.iter().any(|row| row.order_mode == "custom"),
        mode_new: draft.mode_new,
        mode_existing: !draft.mode_new,
        note: consequences(draft.mode_new, &draft.new_name, target_name),
        rows: listed.rows.clone(),
        new_name: draft.new_name.clone(),
        target_id: draft.target_id,
        error,
    }
}

fn consequences(mode_new: bool, name: &str, target_name: &str) -> String {
    if mode_new {
        let trimmed = name.trim();
        let label = if trimmed.is_empty() {
            "a new watchlist"
        } else {
            trimmed
        };
        return format!(
            "Items will be combined into “{label}”. All selected source watchlists will be removed."
        );
    }
    let label = if target_name.is_empty() {
        "the selected target"
    } else {
        target_name
    };
    format!("Items will be combined into “{label}”. Other selected watchlists will be removed.")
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
