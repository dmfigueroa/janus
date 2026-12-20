use super::browse::{self, BrowseFilters, BrowseLoadError, BrowseView};
use super::lifecycle::{
    CardAction, CardReceipt, LifecycleOutcome, RotateCard, RotateOutcome, RotatedCard, SkipOutcome, UndoOutcome,
};
use super::web::{self, ListFilters};
use super::{WatchlistSurface, Watchlists};
use crate::features::lineups;
use crate::http::{
    FormOrJson, Representation, ResponseFormat, UndoNotice, is_htmx_request, json_response, parse_positive_id,
    render_notification_oob, see_other, see_other_owned, set_header, with_api_vary,
};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};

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
    loaded: Option<String>,
}

struct Saved {
    code: &'static str,
    message: String,
    item_id: Option<i64>,
    receipt: Option<(i64, Value)>,
    notice: String,
    undo: Option<StoredUndo>,
}
struct StoredUndo {
    item_id: i64,
    action_name: &'static str,
    previous_position: String,
    applied_position: String,
}
enum Rejection {
    NotFound,
    Conflict(&'static str, &'static str),
    BadRequest(&'static str),
    Internal,
}
impl Saved {
    fn plain(code: &'static str, message: &'static str, notice: &'static str) -> Self {
        Self { code, message: message.to_owned(), item_id: None, receipt: None, notice: notice.to_owned(), undo: None }
    }
}

fn parse_card_action(body: &LifecycleBody) -> Result<(i64, CardAction, &'static str), Rejection> {
    let item_id = body.item_id.ok_or(Rejection::BadRequest("itemId is required."))?;
    match body.action.as_str() {
        "watched" => Ok((item_id, CardAction::Watched, "watched")),
        "skip" => Ok((item_id, CardAction::Skip, "skip")),
        _ => Err(Rejection::BadRequest("action must be watched or skip.")),
    }
}

fn map_lifecycle(
    label: &str,
    id: i64,
    outcome: Result<LifecycleOutcome, sea_orm::DbErr>,
    saved: Saved,
) -> Result<Saved, Rejection> {
    match outcome {
        Ok(LifecycleOutcome::Updated) => Ok(saved),
        Ok(LifecycleOutcome::NotFound) => Err(Rejection::NotFound),
        Err(error) => {
            eprintln!("{label} failed for watchlist {id}: {error}");
            Err(Rejection::Internal)
        }
    }
}

pub(crate) async fn pause(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    Query(filters): Query<ListFilters>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(body): FormOrJson<LifecycleBody>,
) -> Response {
    let result = map_lifecycle(
        "Pause",
        id,
        lists.pause_watchlist(id).await,
        Saved::plain(
            "paused",
            "Watchlist paused.",
            "Watchlist paused. Removed from active rotation. Find it under Paused.",
        ),
    );
    finish(lists, id, filters, body, headers, format, result).await
}

pub(crate) async fn resume(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    Query(filters): Query<ListFilters>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(body): FormOrJson<LifecycleBody>,
) -> Response {
    let result = map_lifecycle(
        "Resume",
        id,
        lists.resume_watchlist(id).await,
        Saved::plain("resumed", "Watchlist resumed.", "Watchlist returned to rotation."),
    );
    finish(lists, id, filters, body, headers, format, result).await
}

pub(crate) async fn skip(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    Query(filters): Query<ListFilters>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(body): FormOrJson<LifecycleBody>,
) -> Response {
    let result = match lists.skip_watchlist(id).await {
        Ok(SkipOutcome::Skipped) => Ok(Saved::plain("skipped", "Watchlist skipped.", "")),
        Ok(SkipOutcome::NotFound) => Err(Rejection::NotFound),
        Ok(SkipOutcome::Paused) => Err(Rejection::Conflict("validation_error", "Paused watchlists cannot be skipped.")),
        Err(error) => {
            eprintln!("Skip failed for watchlist {id}: {error}");
            Err(Rejection::Internal)
        }
    };
    finish(lists, id, filters, body, headers, format, result).await
}

pub(crate) async fn rotate(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    Query(filters): Query<ListFilters>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(body): FormOrJson<LifecycleBody>,
) -> Response {
    let result = match parse_card_action(&body) {
        Err(rejection) => Err(rejection),
        Ok((item_id, action, action_name)) => match lists
            .rotate_card(RotateCard { watchlist_id: id, item_id, action })
            .await
        {
            Ok(RotateOutcome::Applied(RotatedCard { receipt, item, watchlist_name })) => {
                let notice = match action {
                    CardAction::Watched => format!("Marked {} watched", browse::next_item_label(&item)),
                    CardAction::Skip => format!("{watchlist_name} moved to back of rotation"),
                };
                Ok(Saved {
                    code: "rotated",
                    message: notice.clone(),
                    item_id: Some(item_id),
                    notice,
                    undo: Some(StoredUndo {
                        item_id,
                        action_name,
                        previous_position: receipt.previous_position.clone().unwrap_or_default(),
                        applied_position: receipt.applied_position.clone(),
                    }),
                    receipt: Some((
                        id,
                        json!({
                            "watchlistId": id, "itemId": item_id, "action": action_name,
                            "previousPosition": receipt.previous_position, "appliedPosition": receipt.applied_position,
                        }),
                    )),
                })
            }
            Ok(RotateOutcome::Inactive) => Err(Rejection::Conflict("inactive", "This watchlist is no longer active.")),
            Ok(RotateOutcome::Stale) => {
                Err(Rejection::Conflict("stale", "The next item changed. Refresh and try again."))
            }
            Err(error) => {
                eprintln!("Card rotation failed for watchlist {id}, item {item_id}: {error}");
                Err(Rejection::Internal)
            }
        },
    };
    finish(lists, id, filters, body, headers, format, result).await
}

pub(crate) async fn undo(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    Query(filters): Query<ListFilters>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(body): FormOrJson<LifecycleBody>,
) -> Response {
    let result = match parse_card_action(&body) {
        Err(rejection) => Err(rejection),
        Ok(_) if body.applied_position.is_empty() => Err(Rejection::BadRequest("appliedPosition is required.")),
        Ok((item_id, action, _)) => {
            let receipt = CardReceipt {
                watchlist_id: id,
                item_id,
                action,
                previous_position: body.previous_position.clone().filter(|position| !position.is_empty()),
                applied_position: body.applied_position.clone(),
            };
            match lists.undo_card(receipt).await {
                Ok(UndoOutcome::Restored) => Ok(Saved::plain("restored", "Watchlist card undone.", "Undone.")),
                Ok(UndoOutcome::Unavailable) => Err(Rejection::Conflict(
                    "unavailable",
                    "This watchlist changed since that action. Undo is no longer available.",
                )),
                Err(error) => {
                    eprintln!("Card undo failed for watchlist {id}, item {item_id}: {error}");
                    Err(Rejection::Internal)
                }
            }
        }
    };
    finish(lists, id, filters, body, headers, format, result).await
}

async fn finish(
    lists: Watchlists,
    id: i64,
    filters: ListFilters,
    body: LifecycleBody,
    headers: HeaderMap,
    format: ResponseFormat,
    result: Result<Saved, Rejection>,
) -> Response {
    let saved = match result {
        Ok(saved) => saved,
        Err(rejection) => return reject(rejection, &body, &headers, format),
    };
    if is_htmx_request(&headers) {
        return match render_surface(&lists, &filters, &body, &headers, &saved).await {
            Ok(html) => with_api_vary(Html(html).into_response()),
            Err(rejection) => reject(rejection, &body, &headers, format),
        };
    }
    if format.representation() == Representation::Html {
        return match WatchlistSurface::from_lifecycle(&body.surface) {
            WatchlistSurface::WatchNow => see_other("/"),
            WatchlistSurface::Lineup => parse_positive_id(&body.lineup_id)
                .map_or_else(|| see_other("/"), |lid| see_other_owned(format!("/rotations/custom/{lid}"))),
            _ => see_other("/watchlists"),
        };
    }
    let mut payload = json!({ "success": true, "code": saved.code, "message": saved.message, "watchlistId": id });
    if let Some(item_id) = saved.item_id {
        payload["watchlistItemId"] = json!(item_id);
    }
    if let Some((_, receipt)) = saved.receipt {
        payload["receipt"] = receipt;
    }
    json_response(StatusCode::OK, payload)
}

async fn render_surface(
    lists: &Watchlists,
    filters: &ListFilters,
    body: &LifecycleBody,
    headers: &HeaderMap,
    saved: &Saved,
) -> Result<String, Rejection> {
    let surface = WatchlistSurface::from_lifecycle(&body.surface);
    let (markup, target) = match surface {
        WatchlistSurface::WatchNow => {
            let selected = lineups::web::current_url_lineup(headers);
            let watch_now = lineups::WatchNow::load(lists, selected.as_deref()).await.map_err(|error| {
                eprintln!("Watch Now lifecycle refresh failed: {error}");
                Rejection::Internal
            })?;
            (lineups::web::render_watch_now_fragment(&watch_now).map_err(|_| Rejection::Internal)?, "#watch-now")
        }
        WatchlistSurface::Lineup => {
            let lineup_id = parse_positive_id(&body.lineup_id).ok_or(Rejection::BadRequest("Invalid lineupId."))?;
            let custom = lineups::read_custom_lineup_eligible(lists, lineup_id)
                .await
                .map_err(|error| {
                    eprintln!("Lineup lifecycle refresh failed for {lineup_id}: {error}");
                    Rejection::Internal
                })?
                .ok_or(Rejection::NotFound)?;
            (lineups::web::render_custom_lineup_fragment(&custom).map_err(|_| Rejection::Internal)?, "#lineup-detail")
        }
        _ => {
            let browse_filters = BrowseFilters {
                query: if body.query.is_empty() { filters.query.clone() } else { body.query.clone() },
                cursor: if body.cursor.is_empty() { filters.cursor.clone() } else { Some(body.cursor.clone()) },
                loaded: web::parse_loaded(body.loaded.as_deref().or(filters.loaded.as_deref())),
                append: false,
            };
            let view = BrowseView::load(lists, &browse_filters).await.map_err(|error| match error {
                BrowseLoadError::InvalidCursor => Rejection::BadRequest("Invalid watchlist cursor."),
                BrowseLoadError::Database(error) => {
                    eprintln!("Lifecycle refresh failed: {error}");
                    Rejection::Internal
                }
            })?;
            (web::render_browse(&view).map_err(|_| Rejection::Internal)?, "#watchlist-browse")
        }
    };
    if saved.notice.is_empty() {
        return Ok(markup);
    }
    let href = saved.receipt.as_ref().map(|(id, _)| format!("/watchlists/{id}/undo")).unwrap_or_default();
    let undo = saved.undo.as_ref().map(|undo| UndoNotice {
        href: &href,
        target,
        surface: surface.as_str(),
        lineup_id: &body.lineup_id,
        query: &body.query,
        cursor: &body.cursor,
        item_id: undo.item_id,
        action_name: undo.action_name,
        previous_position: &undo.previous_position,
        applied_position: &undo.applied_position,
    });
    let extra = render_notification_oob(&saved.notice, undo).map_err(|_| Rejection::Internal)?;
    Ok(format!("{markup}{extra}"))
}

fn reject(rejection: Rejection, body: &LifecycleBody, headers: &HeaderMap, format: ResponseFormat) -> Response {
    let (status, code, message) = match rejection {
        Rejection::NotFound => (StatusCode::NOT_FOUND, "not_found", "Watchlist not found."),
        Rejection::Conflict(code, message) => (StatusCode::CONFLICT, code, message),
        Rejection::BadRequest(message) => (StatusCode::BAD_REQUEST, "validation_error", message),
        Rejection::Internal => (StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "Unable to update the watchlist."),
    };
    if is_htmx_request(headers) || format.representation() == Representation::Html {
        let mut response = (status, message).into_response();
        set_header(&mut response, "x-janus-message", message);
        return with_api_vary(response);
    }
    let mut payload = json!({ "success": false, "code": code, "message": message });
    if let Some(item_id) = body.item_id {
        payload["watchlistItemId"] = json!(item_id);
    }
    json_response(status, payload)
}
