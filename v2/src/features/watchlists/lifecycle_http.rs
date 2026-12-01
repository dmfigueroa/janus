use super::Watchlists;
use super::browse::{BrowseError, BrowseFilters, BrowseView};
use super::web::{self, ListFilters};
use super::write::{
    CardAction, LifecycleOutcome, RotateCard, RotateOutcome, SkipOutcome, UndoCard, UndoOutcome,
};
use crate::features::lineups::{self, Lineup, LineupReference};
use crate::http::{
    FormOrJson, Representation, ResponseFormat, is_htmx_request, see_other, see_other_owned,
    with_api_vary,
};
use askama::Template;
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde::Deserialize;

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct LifecycleBody {
    surface: String,
    #[serde(rename = "lineupId")]
    lineup_id: String,
    query: String,
    cursor: String,
    #[serde(rename = "itemId")]
    item_id: Option<i64>,
    action: String,
    #[serde(rename = "previousPosition")]
    previous_position: Option<String>,
    #[serde(rename = "appliedPosition")]
    applied_position: String,
}

#[derive(Template)]
#[template(path = "notification-oob.html")]
struct NoticeFragment<'a> {
    notice: &'a Notice<'a>,
}

struct Notice<'a> {
    message: &'a str,
    undo: Option<UndoNotice<'a>>,
}

struct UndoNotice<'a> {
    href: &'a str,
    target: &'a str,
    surface: &'a str,
    lineup_id: &'a str,
    query: &'a str,
    cursor: &'a str,
    item_id: i64,
    action_name: &'a str,
    previous_position: &'a str,
    applied_position: &'a str,
}

struct Saved {
    code: &'static str,
    message: String,
    item_id: Option<i64>,
    receipt: Option<ReceiptBody>,
    notice: String,
    undo: Option<StoredUndo>,
}

struct StoredUndo {
    item_id: i64,
    action_name: &'static str,
    previous_position: String,
    applied_position: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ReceiptBody {
    watchlist_id: i64,
    item_id: i64,
    action: &'static str,
    previous_position: Option<String>,
    applied_position: String,
}

enum Rejection {
    NotFound,
    Conflict(&'static str, &'static str),
    BadRequest(&'static str),
    Internal,
}

pub(crate) async fn pause(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    Query(filters): Query<ListFilters>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(body): FormOrJson<LifecycleBody>,
) -> Response {
    let saved = match lists.pause_watchlist(id).await {
        Ok(LifecycleOutcome::Updated) => Saved::plain(
            "paused",
            "Watchlist paused.",
            "Watchlist paused. Removed from active rotation. Find it under Paused.",
        ),
        Ok(LifecycleOutcome::NotFound) => {
            return reject(Rejection::NotFound, &body, &headers, format);
        }
        Err(error) => {
            eprintln!("Pause failed for watchlist {id}: {error}");
            return reject(Rejection::Internal, &body, &headers, format);
        }
    };
    respond(lists, id, filters, body, headers, format, saved).await
}

pub(crate) async fn resume(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    Query(filters): Query<ListFilters>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(body): FormOrJson<LifecycleBody>,
) -> Response {
    let saved = match lists.resume_watchlist(id).await {
        Ok(LifecycleOutcome::Updated) => Saved::plain(
            "resumed",
            "Watchlist resumed.",
            "Watchlist returned to rotation.",
        ),
        Ok(LifecycleOutcome::NotFound) => {
            return reject(Rejection::NotFound, &body, &headers, format);
        }
        Err(error) => {
            eprintln!("Resume failed for watchlist {id}: {error}");
            return reject(Rejection::Internal, &body, &headers, format);
        }
    };
    respond(lists, id, filters, body, headers, format, saved).await
}

pub(crate) async fn skip(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    Query(filters): Query<ListFilters>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(body): FormOrJson<LifecycleBody>,
) -> Response {
    let saved = match lists.skip_watchlist(id).await {
        Ok(SkipOutcome::Skipped) => Saved::plain("skipped", "Watchlist skipped.", ""),
        Ok(SkipOutcome::NotFound) => return reject(Rejection::NotFound, &body, &headers, format),
        Ok(SkipOutcome::Paused) => {
            return reject(
                Rejection::Conflict("validation_error", "Paused watchlists cannot be skipped."),
                &body,
                &headers,
                format,
            );
        }
        Err(error) => {
            eprintln!("Skip failed for watchlist {id}: {error}");
            return reject(Rejection::Internal, &body, &headers, format);
        }
    };
    respond(lists, id, filters, body, headers, format, saved).await
}

pub(crate) async fn rotate(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    Query(filters): Query<ListFilters>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(body): FormOrJson<LifecycleBody>,
) -> Response {
    let Some(item_id) = body.item_id else {
        return reject(
            Rejection::BadRequest("itemId is required."),
            &body,
            &headers,
            format,
        );
    };
    let Some(action) = card_action(&body.action) else {
        return reject(
            Rejection::BadRequest("action must be watched or skip."),
            &body,
            &headers,
            format,
        );
    };
    let label = lists
        .item(id, item_id)
        .await
        .ok()
        .flatten()
        .map(|item| super::browse::next_item_label(&item));
    let name = lists
        .record(id)
        .await
        .ok()
        .flatten()
        .map(|record| record.name);
    let saved = match lists
        .rotate_card(RotateCard {
            watchlist_id: id,
            item_id,
            action,
        })
        .await
    {
        Ok(RotateOutcome::Applied(receipt)) => {
            let notice = match action {
                CardAction::Watched => format!(
                    "Marked {} watched",
                    label.unwrap_or_else(|| "the next item".to_owned())
                ),
                CardAction::Skip => format!(
                    "{} moved to back of rotation",
                    name.unwrap_or_else(|| "Watchlist".to_owned())
                ),
            };
            Saved {
                code: "rotated",
                message: notice.clone(),
                item_id: Some(item_id),
                notice,
                undo: Some(StoredUndo {
                    item_id,
                    action_name: action_name(action),
                    previous_position: receipt.previous_position.clone().unwrap_or_default(),
                    applied_position: receipt.applied_position.clone(),
                }),
                receipt: Some(ReceiptBody {
                    watchlist_id: id,
                    item_id,
                    action: action_name(action),
                    previous_position: receipt.previous_position,
                    applied_position: receipt.applied_position,
                }),
            }
        }
        Ok(RotateOutcome::Inactive) => {
            return reject(
                Rejection::Conflict("inactive", "This watchlist is no longer active."),
                &body,
                &headers,
                format,
            );
        }
        Ok(RotateOutcome::Stale) => {
            return reject(
                Rejection::Conflict("stale", "The next item changed. Refresh and try again."),
                &body,
                &headers,
                format,
            );
        }
        Err(error) => {
            eprintln!("Card rotation failed for watchlist {id}, item {item_id}: {error}");
            return reject(Rejection::Internal, &body, &headers, format);
        }
    };
    respond(lists, id, filters, body, headers, format, saved).await
}

pub(crate) async fn undo(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    Query(filters): Query<ListFilters>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(body): FormOrJson<LifecycleBody>,
) -> Response {
    let Some(item_id) = body.item_id else {
        return reject(
            Rejection::BadRequest("itemId is required."),
            &body,
            &headers,
            format,
        );
    };
    let Some(action) = card_action(&body.action) else {
        return reject(
            Rejection::BadRequest("action must be watched or skip."),
            &body,
            &headers,
            format,
        );
    };
    if body.applied_position.is_empty() {
        return reject(
            Rejection::BadRequest("appliedPosition is required."),
            &body,
            &headers,
            format,
        );
    }
    let saved = match lists
        .undo_card(UndoCard {
            watchlist_id: id,
            item_id,
            action,
            previous_position: body
                .previous_position
                .clone()
                .filter(|position| !position.is_empty()),
            applied_position: body.applied_position.clone(),
        })
        .await
    {
        Ok(UndoOutcome::Restored) => Saved::plain("restored", "Watchlist card undone.", "Undone."),
        Ok(UndoOutcome::Unavailable) => {
            return reject(
                Rejection::Conflict(
                    "unavailable",
                    "This watchlist changed since that action. Undo is no longer available.",
                ),
                &body,
                &headers,
                format,
            );
        }
        Err(error) => {
            eprintln!("Card undo failed for watchlist {id}, item {item_id}: {error}");
            return reject(Rejection::Internal, &body, &headers, format);
        }
    };
    respond(lists, id, filters, body, headers, format, saved).await
}

impl Saved {
    fn plain(code: &'static str, message: &'static str, notice: &'static str) -> Self {
        Self {
            code,
            message: message.to_owned(),
            item_id: None,
            receipt: None,
            notice: notice.to_owned(),
            undo: None,
        }
    }
}

fn card_action(value: &str) -> Option<CardAction> {
    match value {
        "watched" => Some(CardAction::Watched),
        "skip" => Some(CardAction::Skip),
        _ => None,
    }
}

fn action_name(action: CardAction) -> &'static str {
    match action {
        CardAction::Watched => "watched",
        CardAction::Skip => "skip",
    }
}

async fn respond(
    lists: Watchlists,
    id: i64,
    filters: ListFilters,
    body: LifecycleBody,
    headers: HeaderMap,
    format: ResponseFormat,
    saved: Saved,
) -> Response {
    if is_htmx_request(&headers) {
        return match render_surface(&lists, &filters, &body, &saved).await {
            Ok(html) => with_api_vary(Html(html).into_response()),
            Err(rejection) => reject(rejection, &body, &headers, format),
        };
    }
    if format.representation() == Representation::Html {
        return match body.surface.as_str() {
            "watch-now" => see_other("/v2"),
            "lineup" => match parse_lineup_id(&body.lineup_id) {
                Some(lineup_id) => see_other_owned(format!("/v2/rotations/custom/{lineup_id}")),
                None => see_other("/v2"),
            },
            _ => see_other("/v2/watchlists"),
        };
    }
    json_outcome(StatusCode::OK, id, &saved)
}

async fn render_surface(
    lists: &Watchlists,
    filters: &ListFilters,
    body: &LifecycleBody,
    saved: &Saved,
) -> Result<String, Rejection> {
    let surface = body.surface.as_str();
    let (markup, target) = match surface {
        "watch-now" => {
            let all_lineups = lineups::read_lineups(lists).await.map_err(|error| {
                eprintln!("Watch Now lifecycle refresh failed: {error}");
                Rejection::Internal
            })?;
            let html = lineups::web::render_watch_now_fragment(&all_lineups)
                .map_err(|_| Rejection::Internal)?;
            (html, "#watch-now")
        }
        "lineup" => {
            let lineup_id = parse_lineup_id(&body.lineup_id)
                .ok_or(Rejection::BadRequest("Invalid lineupId."))?;
            let lineup = lineups::read_lineup(lists, LineupReference::Custom(lineup_id))
                .await
                .map_err(|error| {
                    eprintln!("Lineup lifecycle refresh failed for {lineup_id}: {error}");
                    Rejection::Internal
                })?;
            let Some(Lineup::Custom(custom)) = lineup else {
                return Err(Rejection::NotFound);
            };
            let html = lineups::web::render_custom_lineup_fragment(&custom)
                .map_err(|_| Rejection::Internal)?;
            (html, "#lineup-detail")
        }
        _ => {
            let summaries = lists.all_summaries().await.map_err(|error| {
                eprintln!("Lifecycle refresh failed: {error}");
                Rejection::Internal
            })?;
            let view = BrowseView::build(&summaries, &refresh_filters(filters, body)).map_err(
                |error| match error {
                    BrowseError::InvalidCursor => {
                        Rejection::BadRequest("Invalid watchlist cursor.")
                    }
                },
            )?;
            let html = web::render_browse(&view).map_err(|_| Rejection::Internal)?;
            (html, "#watchlist-browse")
        }
    };
    if saved.notice.is_empty() {
        return Ok(markup);
    }
    let href = undo_href(saved);
    let undo = saved.undo.as_ref().map(|undo| UndoNotice {
        href: &href,
        target,
        surface,
        lineup_id: &body.lineup_id,
        query: &body.query,
        cursor: &body.cursor,
        item_id: undo.item_id,
        action_name: undo.action_name,
        previous_position: &undo.previous_position,
        applied_position: &undo.applied_position,
    });
    let notice = Notice {
        message: &saved.notice,
        undo,
    };
    let extra = NoticeFragment { notice: &notice }
        .render()
        .map_err(|_| Rejection::Internal)?;
    Ok(format!("{markup}{extra}"))
}

fn parse_lineup_id(raw: &str) -> Option<i64> {
    raw.trim().parse::<i64>().ok().filter(|id| *id > 0)
}

fn refresh_filters(filters: &ListFilters, body: &LifecycleBody) -> BrowseFilters {
    BrowseFilters {
        query: if body.query.is_empty() {
            filters.query.clone()
        } else {
            body.query.clone()
        },
        cursor: if body.cursor.is_empty() {
            filters.cursor.clone()
        } else {
            Some(body.cursor.clone())
        },
    }
}

fn undo_href(saved: &Saved) -> String {
    saved
        .receipt
        .as_ref()
        .map(|receipt| format!("/v2/watchlists/{}/undo", receipt.watchlist_id))
        .unwrap_or_default()
}

fn reject(
    rejection: Rejection,
    body: &LifecycleBody,
    headers: &HeaderMap,
    format: ResponseFormat,
) -> Response {
    let (status, code, message) = match rejection {
        Rejection::NotFound => (StatusCode::NOT_FOUND, "not_found", "Watchlist not found."),
        Rejection::Conflict(code, message) => (StatusCode::CONFLICT, code, message),
        Rejection::BadRequest(message) => (StatusCode::BAD_REQUEST, "validation_error", message),
        Rejection::Internal => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            "Unable to update the watchlist.",
        ),
    };
    if is_htmx_request(headers) || format.representation() == Representation::Html {
        let mut response = (status, message).into_response();
        if let Ok(value) = HeaderValue::from_str(message) {
            response
                .headers_mut()
                .insert(HeaderName::from_static("x-janus-message"), value);
        }
        return with_api_vary(response);
    }
    json_message(status, false, code, message, body.item_id)
}

fn json_outcome(status: StatusCode, watchlist_id: i64, saved: &Saved) -> Response {
    let mut body = serde_json::json!({
        "success": true,
        "code": saved.code,
        "message": saved.message,
        "watchlistId": watchlist_id,
    });
    if let Some(item_id) = saved.item_id {
        body["watchlistItemId"] = serde_json::json!(item_id);
    }
    if let Some(receipt) = &saved.receipt {
        body["receipt"] = serde_json::to_value(receipt).unwrap_or(serde_json::Value::Null);
    }
    json_response(status, body)
}

fn json_message(
    status: StatusCode,
    success: bool,
    code: &str,
    message: &str,
    item_id: Option<i64>,
) -> Response {
    let mut body = serde_json::json!({
        "success": success,
        "code": code,
        "message": message,
    });
    if let Some(item_id) = item_id {
        body["watchlistItemId"] = serde_json::json!(item_id);
    }
    json_response(status, body)
}

fn json_response(status: StatusCode, body: serde_json::Value) -> Response {
    let mut response = Json(body).into_response();
    *response.status_mut() = status;
    with_api_vary(response)
}
