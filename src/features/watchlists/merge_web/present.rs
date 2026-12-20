//! Rendered merge confirmation and the JSON envelope for the same inputs.

use super::super::CountedWatchlist;
use super::super::ItemOrderMode;
use super::super::format::{MAX_WATCHLIST_NAME_CHARS, format_count};
use super::super::web::respond::json_response;
use crate::features::watchlists::merge::{MergeInput, MergeInputTarget};
use crate::http::{Representation, ResponseFormat, render_notification_oob, with_api_vary};
use askama::Template;
use axum::{
    http::{HeaderName, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde_json::json;

pub(super) const SOURCES_MESSAGE: &str = "At least one source watchlist must be selected";
pub(super) const FAILED_MESSAGE: &str = "Failed to merge watchlists";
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum MergeDestinationMode {
    #[default]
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

#[derive(Default)]
pub(super) struct Listed {
    pub(super) rows: Vec<MergeRow>,
    pub(super) missing: bool,
}

#[derive(Clone, Default)]
pub(super) struct Draft {
    pub(super) sources: Vec<i64>,
    destination: MergeDestinationMode,
    new_name: String,
    target_id: i64,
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
            MergeDestinationMode::New if self.new_name.trim().is_empty() => {
                Some("Please enter a name for the new watchlist")
            }
            MergeDestinationMode::New
                if self.new_name.trim().chars().count() > MAX_WATCHLIST_NAME_CHARS =>
            {
                Some("Watchlist name must be 120 characters or fewer")
            }
            MergeDestinationMode::Existing if self.target_id <= 0 => {
                Some("Please select a target watchlist")
            }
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
        return json_response(
            status,
            json!({ "success": false, "code": code, "message": message }),
        );
    }
    form_html(
        listed,
        &draft,
        Some(message.to_owned()),
        (code == "not_found").then_some(REFRESH_TRIGGER),
    )
}

pub(super) fn merged(format: ResponseFormat, target_id: i64, deleted: Vec<i64>) -> Response {
    if format.representation() == Representation::Json {
        return json_response(
            StatusCode::OK,
            json!({
                "success": true,
                "code": "merged",
                "message": "Watchlists merged.",
                "targetWatchlistId": target_id,
                "deletedSourceWatchlistIds": deleted,
            }),
        );
    }
    let Ok(shell) = MergeShell.render() else {
        return internal_html("merge shell");
    };
    let notice = match render_notification_oob("Watchlists merged successfully", None) {
        Ok(notice) => notice,
        Err(error) => return internal(format, error),
    };
    html_response(shell + &notice, Some(FINISHED_TRIGGER))
}

pub(super) fn dialog_json(listed: &Listed) -> Response {
    let watchlists: Vec<_> = listed
        .rows
        .iter()
        .map(|row| json!({ "id": row.id, "name": row.name, "itemOrderMode": row.order_mode }))
        .collect();
    json_response(StatusCode::OK, json!({ "watchlists": watchlists }))
}

pub(super) fn form_html(
    listed: &Listed,
    draft: &Draft,
    error: Option<String>,
    trigger: Option<&str>,
) -> Response {
    let form = MergeForm {
        count: listed.rows.len(),
        custom: listed.rows.iter().any(|row| row.order_mode == "custom"),
        destination: draft.destination,
        rows: listed.rows.clone(),
        new_name: draft.new_name.clone(),
        target_id: draft.target_id,
        error,
    };
    match (MergeFormTemplate { form: &form }).render() {
        Ok(html) => html_response(html, trigger),
        Err(error) => internal_html(error),
    }
}

pub(super) fn internal(format: ResponseFormat, error: impl std::fmt::Display) -> Response {
    eprintln!("Watchlist merge dialog failed: {error}");
    if format.representation() == Representation::Json {
        return json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "success": false, "code": "internal_error", "message": FAILED_MESSAGE }),
        );
    }
    internal_html(error)
}

fn html_response(html: String, trigger: Option<&str>) -> Response {
    let mut response = (StatusCode::OK, Html(html)).into_response();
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
