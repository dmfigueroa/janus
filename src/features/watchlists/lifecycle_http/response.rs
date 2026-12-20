use super::super::browse::{BrowseFilters, BrowseLoadError, BrowseView};
use super::super::web::respond::json_response;
use super::super::web::{self, ListFilters};
use super::super::{WatchlistSurface, Watchlists};
use super::LifecycleBody;
use crate::features::lineups;
use crate::http::{
    Representation, ResponseFormat, UndoNotice, is_htmx_request, render_notification_oob,
    see_other, see_other_owned, with_api_vary,
};
use axum::{
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde_json::{Value, json};

pub(super) struct Saved {
    pub(super) code: &'static str,
    pub(super) message: String,
    pub(super) item_id: Option<i64>,
    pub(super) receipt: Option<(i64, Value)>,
    pub(super) notice: String,
    pub(super) undo: Option<StoredUndo>,
}

pub(super) struct StoredUndo {
    pub(super) item_id: i64,
    pub(super) action_name: &'static str,
    pub(super) previous_position: String,
    pub(super) applied_position: String,
}

pub(super) enum Rejection {
    NotFound,
    Conflict(&'static str, &'static str),
    BadRequest(&'static str),
    Internal,
}

impl Saved {
    pub(super) fn plain(code: &'static str, message: &'static str, notice: &'static str) -> Self {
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

pub(super) async fn respond(
    lists: Watchlists,
    id: i64,
    filters: ListFilters,
    body: LifecycleBody,
    headers: HeaderMap,
    format: ResponseFormat,
    saved: Saved,
) -> Response {
    if is_htmx_request(&headers) {
        return match render_surface(&lists, &filters, &body, &headers, &saved).await {
            Ok(html) => with_api_vary(Html(html).into_response()),
            Err(rejection) => reject(rejection, &body, &headers, format),
        };
    }
    if format.representation() == Representation::Html {
        return match WatchlistSurface::from_lifecycle(&body.surface) {
            WatchlistSurface::WatchNow => see_other("/"),
            WatchlistSurface::Lineup => match parse_lineup_id(&body.lineup_id) {
                Some(lineup_id) => see_other_owned(format!("/rotations/custom/{lineup_id}")),
                None => see_other("/"),
            },
            WatchlistSurface::Home | WatchlistSurface::Browse | WatchlistSurface::Detail => {
                see_other("/watchlists")
            }
        };
    }
    let mut payload = json!({
        "success": true,
        "code": saved.code,
        "message": saved.message,
        "watchlistId": id,
    });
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
            let watch_now = lineups::WatchNow::load(lists, selected.as_deref())
                .await
                .map_err(|error| {
                    eprintln!("Watch Now lifecycle refresh failed: {error}");
                    Rejection::Internal
                })?;
            (
                lineups::web::render_watch_now_fragment(&watch_now)
                    .map_err(|_| Rejection::Internal)?,
                "#watch-now",
            )
        }
        WatchlistSurface::Lineup => {
            let lineup_id = parse_lineup_id(&body.lineup_id)
                .ok_or(Rejection::BadRequest("Invalid lineupId."))?;
            let custom = lineups::read_custom_lineup_eligible(lists, lineup_id)
                .await
                .map_err(|error| {
                    eprintln!("Lineup lifecycle refresh failed for {lineup_id}: {error}");
                    Rejection::Internal
                })?
                .ok_or(Rejection::NotFound)?;
            (
                lineups::web::render_custom_lineup_fragment(&custom)
                    .map_err(|_| Rejection::Internal)?,
                "#lineup-detail",
            )
        }
        WatchlistSurface::Home | WatchlistSurface::Browse | WatchlistSurface::Detail => {
            let browse_filters = BrowseFilters {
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
                loaded: web::parse_loaded(body.loaded.as_deref().or(filters.loaded.as_deref())),
                append: false,
            };
            let view =
                BrowseView::load(lists, &browse_filters)
                    .await
                    .map_err(|error| match error {
                        BrowseLoadError::InvalidCursor => {
                            Rejection::BadRequest("Invalid watchlist cursor.")
                        }
                        BrowseLoadError::Database(error) => {
                            eprintln!("Lifecycle refresh failed: {error}");
                            Rejection::Internal
                        }
                    })?;
            (
                web::render_browse(&view).map_err(|_| Rejection::Internal)?,
                "#watchlist-browse",
            )
        }
    };
    if saved.notice.is_empty() {
        return Ok(markup);
    }
    let href = saved
        .receipt
        .as_ref()
        .map(|(watchlist_id, _)| format!("/watchlists/{watchlist_id}/undo"))
        .unwrap_or_default();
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

fn parse_lineup_id(raw: &str) -> Option<i64> {
    raw.trim().parse::<i64>().ok().filter(|id| *id > 0)
}

pub(super) fn reject(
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
    let mut payload = json!({ "success": false, "code": code, "message": message });
    if let Some(item_id) = body.item_id {
        payload["watchlistItemId"] = json!(item_id);
    }
    json_response(status, payload)
}
