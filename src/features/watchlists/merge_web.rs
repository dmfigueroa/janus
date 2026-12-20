use super::format::{MAX_WATCHLIST_NAME_CHARS, format_count};
use super::merge::{MergeInput, MergeInputTarget, MergeOutcome, MergeRejection, MergeRequest};
use super::{CountedWatchlist, ItemOrderMode, Watchlists};
use crate::http::{
    Representation, ResponseFormat, is_json_content_type, json_response, render_notification_oob, set_header, tpl,
    with_api_vary,
};
use askama::Template;
use axum::{
    body::Body,
    extract::{RawQuery, Request, State},
    http::StatusCode,
    response::{Html, IntoResponse, Response},
};
use form_urlencoded::parse;
use serde::Deserialize;
use serde_json::json;
use std::collections::{HashMap, HashSet};

const SOURCES_MESSAGE: &str = "At least one source watchlist must be selected";
const FAILED_MESSAGE: &str = "Failed to merge watchlists";
const REFRESH_TRIGGER: &str = r#"{"watchlist-saved":{"mode":"merge"}}"#;
const FINISHED_TRIGGER: &str =
    r##"{"dialog-close":"#watchlist-merge-dialog","merge-finished":true,"watchlist-saved":{"mode":"merge"}}"##;

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct MergeFields {
    source_watchlist_ids: Vec<i64>,
    target_mode: String,
    new_watchlist_name: String,
    target_watchlist_id: Option<i64>,
}

#[derive(Clone)]
struct MergeRow {
    id: i64,
    name: String,
    order_mode: &'static str,
    order_label: &'static str,
    item_count_label: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum MergeDestinationMode {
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
tpl!(MergeFormTemplate<'a>, "watchlist-merge-form.html", form: &'a MergeForm);
tpl!(MergeShell, "watchlist-merge-shell.html");

#[derive(Default)]
struct Listed {
    rows: Vec<MergeRow>,
    missing: bool,
}

#[derive(Clone, Default)]
struct Draft {
    sources: Vec<i64>,
    destination: MergeDestinationMode,
    new_name: String,
    target_id: i64,
}
impl Draft {
    fn web_error(&self) -> Option<&'static str> {
        match self.destination {
            MergeDestinationMode::New if self.new_name.trim().is_empty() => {
                Some("Please enter a name for the new watchlist")
            }
            MergeDestinationMode::New if self.new_name.trim().chars().count() > MAX_WATCHLIST_NAME_CHARS => {
                Some("Watchlist name must be 120 characters or fewer")
            }
            MergeDestinationMode::Existing if self.target_id <= 0 => Some("Please select a target watchlist"),
            _ => None,
        }
    }
    fn input(&self) -> MergeInput {
        MergeInput {
            source_watchlist_ids: self.sources.clone(),
            target: match self.destination {
                MergeDestinationMode::New => MergeInputTarget::New(self.new_name.clone()),
                MergeDestinationMode::Existing => MergeInputTarget::Existing(self.target_id),
            },
        }
    }
}

fn destination_from_mode(mode: &str) -> MergeDestinationMode {
    if mode == "existing" { MergeDestinationMode::Existing } else { MergeDestinationMode::New }
}

pub async fn merge_form(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    RawQuery(query): RawQuery,
) -> Response {
    let ids: Vec<i64> = parse(query.as_deref().unwrap_or("").as_bytes())
        .filter(|(name, _)| name == "ids")
        .filter_map(|(_, value)| value.parse().ok())
        .collect();
    let listed = match load_listed(&lists, &ids).await {
        Ok(listed) => listed,
        Err(error) => return internal(format, error),
    };
    if ids.is_empty() {
        return refuse(format, &listed, Draft::default(), StatusCode::BAD_REQUEST, "validation_error", SOURCES_MESSAGE);
    }
    if listed.missing {
        return refuse(
            format,
            &listed,
            Draft::default(),
            StatusCode::NOT_FOUND,
            "not_found",
            MergeRejection::NOT_FOUND_MESSAGE,
        );
    }
    if format.representation() == Representation::Json {
        let watchlists: Vec<_> = listed
            .rows
            .iter()
            .map(|row| json!({ "id": row.id, "name": row.name, "itemOrderMode": row.order_mode }))
            .collect();
        return json_response(StatusCode::OK, json!({ "watchlists": watchlists }));
    }
    form_html(&listed, &Draft::default(), None, None)
}

pub async fn merge_submit(State(lists): State<Watchlists>, format: ResponseFormat, request: Request<Body>) -> Response {
    let json = is_json_content_type(request.headers());
    let bytes = http_body_util::BodyExt::collect(request.into_body())
        .await
        .map(|collected| collected.to_bytes())
        .unwrap_or_default();
    let draft = if json {
        match serde_json::from_slice::<MergeFields>(&bytes) {
            Ok(fields) => Draft {
                sources: fields.source_watchlist_ids,
                destination: destination_from_mode(&fields.target_mode),
                new_name: fields.new_watchlist_name,
                target_id: fields.target_watchlist_id.unwrap_or(0),
            },
            Err(error) => {
                return refuse(
                    format,
                    &Listed::default(),
                    Draft::default(),
                    StatusCode::BAD_REQUEST,
                    "validation_error",
                    &error.to_string(),
                );
            }
        }
    } else {
        let pairs: Vec<_> = parse(&bytes).collect();
        let sources = pairs
            .iter()
            .filter(|(key, _)| key == "sourceWatchlistIds")
            .filter_map(|(_, value)| value.parse().ok())
            .collect();
        let value = |key: &str| {
            pairs.iter().find(|(name, _)| name == key).map(|(_, value)| value.to_string()).unwrap_or_default()
        };
        Draft {
            sources,
            destination: destination_from_mode(&value("targetMode")),
            new_name: value("newWatchlistName"),
            target_id: value("targetWatchlistId").parse().unwrap_or(0),
        }
    };
    if let Some(message) = draft.web_error() {
        return refuse_loading(&lists, format, draft, StatusCode::BAD_REQUEST, "validation_error", message).await;
    }
    let request = match MergeRequest::try_from(draft.input()) {
        Ok(request) => request,
        Err(rejection) => {
            return refuse_loading(
                &lists,
                format,
                draft,
                StatusCode::BAD_REQUEST,
                rejection.code.as_str(),
                &rejection.message,
            )
            .await;
        }
    };
    match lists.merge(request).await {
        Ok(MergeOutcome::Merged { target_id, deleted_source_ids }) => merged(format, target_id, deleted_source_ids),
        Ok(MergeOutcome::Rejected(rejection)) => {
            let status =
                if rejection.code.as_str() == "not_found" { StatusCode::NOT_FOUND } else { StatusCode::BAD_REQUEST };
            refuse_loading(&lists, format, draft, status, rejection.code.as_str(), &rejection.message).await
        }
        Err(error) => {
            eprintln!("Watchlist merge failed: {error}");
            refuse_loading(&lists, format, draft, StatusCode::INTERNAL_SERVER_ERROR, "internal_error", FAILED_MESSAGE)
                .await
        }
    }
}

async fn refuse_loading(
    lists: &Watchlists,
    format: ResponseFormat,
    draft: Draft,
    status: StatusCode,
    code: &'static str,
    message: &str,
) -> Response {
    if format.representation() == Representation::Json {
        return refuse(format, &Listed::default(), draft, status, code, message);
    }
    match load_listed(lists, &draft.sources).await {
        Ok(listed) => refuse(format, &listed, draft, status, code, message),
        Err(error) => internal(format, error),
    }
}

async fn load_listed(lists: &Watchlists, ids: &[i64]) -> Result<Listed, sea_orm::DbErr> {
    let counted = lists.counted_records_by_ids(ids).await?;
    let by_id: HashMap<i64, &CountedWatchlist> = counted.iter().map(|entry| (entry.watchlist.id, entry)).collect();
    let (mut rows, mut missing, mut seen) = (Vec::new(), false, HashSet::new());
    for &id in ids {
        if !seen.insert(id) {
            continue;
        }
        match by_id.get(&id) {
            Some(entry) => {
                let custom = entry.watchlist.item_order_mode == ItemOrderMode::Custom;
                rows.push(MergeRow {
                    id: entry.watchlist.id,
                    name: entry.watchlist.name.clone(),
                    order_mode: entry.watchlist.item_order_mode.as_str(),
                    order_label: if custom { "Custom order" } else { "Release order" },
                    item_count_label: format!(
                        "{} item{}",
                        format_count(entry.total_items),
                        if entry.total_items == 1 { "" } else { "s" }
                    ),
                });
            }
            None => missing = true,
        }
    }
    Ok(Listed { rows, missing })
}

fn refuse(
    format: ResponseFormat,
    listed: &Listed,
    draft: Draft,
    status: StatusCode,
    code: &'static str,
    message: &str,
) -> Response {
    if format.representation() == Representation::Json {
        return json_response(status, json!({ "success": false, "code": code, "message": message }));
    }
    form_html(listed, &draft, Some(message.to_owned()), (code == "not_found").then_some(REFRESH_TRIGGER))
}
fn merged(format: ResponseFormat, target_id: i64, deleted: Vec<i64>) -> Response {
    if format.representation() == Representation::Json {
        return json_response(
            StatusCode::OK,
            json!({
                "success": true, "code": "merged", "message": "Watchlists merged.",
                "targetWatchlistId": target_id, "deletedSourceWatchlistIds": deleted,
            }),
        );
    }
    let Ok(shell) = (MergeShell {}).render() else {
        return internal_html("merge shell");
    };
    match render_notification_oob("Watchlists merged successfully", None) {
        Ok(notice) => html_response(shell + &notice, Some(FINISHED_TRIGGER)),
        Err(error) => internal(format, error),
    }
}
fn form_html(listed: &Listed, draft: &Draft, error: Option<String>, trigger: Option<&str>) -> Response {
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
fn internal(format: ResponseFormat, error: impl std::fmt::Display) -> Response {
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
    if let Some(trigger) = trigger {
        set_header(&mut response, "hx-trigger", trigger);
    }
    with_api_vary(response)
}
fn internal_html(error: impl std::fmt::Display) -> Response {
    eprintln!("Watchlist merge render failed: {error}");
    with_api_vary((StatusCode::INTERNAL_SERVER_ERROR, FAILED_MESSAGE).into_response())
}
