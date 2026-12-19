use super::super::browse::{BrowseFilters, BrowseLoadError, BrowseView};
use super::super::web::{self, ListFilters};
use super::super::{WatchlistSurface, Watchlists};
use super::browse_oob::render_browse_rotate_oob;
use super::{LifecycleBody, Rejection, Saved};
use crate::features::lineups;
use crate::http::{
    Representation, ResponseFormat, UndoNotice, is_htmx_request, render_notification_oob,
    see_other, see_other_owned, with_api_vary,
};
use axum::{
    Json,
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
};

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
        return match render_surface(&lists, id, &filters, &body, &headers, &saved).await {
            Ok((html, reswap_none)) => {
                let mut response = Html(html).into_response();
                if reswap_none {
                    response.headers_mut().insert(
                        HeaderName::from_static("hx-reswap"),
                        HeaderValue::from_static("none"),
                    );
                }
                with_api_vary(response)
            }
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
    json_outcome(StatusCode::OK, id, &saved)
}

async fn render_surface(
    lists: &Watchlists,
    id: i64,
    filters: &ListFilters,
    body: &LifecycleBody,
    headers: &HeaderMap,
    saved: &Saved,
) -> Result<(String, bool), Rejection> {
    let surface = WatchlistSurface::from_lifecycle(&body.surface);
    let (markup, target, reswap_none) = match surface {
        WatchlistSurface::WatchNow => {
            let selected = lineups::web::current_url_lineup(headers);
            let watch_now = lineups::WatchNow::load(lists, selected.as_deref())
                .await
                .map_err(|error| {
                    eprintln!("Watch Now lifecycle refresh failed: {error}");
                    Rejection::Internal
                })?;
            let html = lineups::web::render_watch_now_fragment(&watch_now)
                .map_err(|_| Rejection::Internal)?;
            (html, "#watch-now", false)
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
            let html = lineups::web::render_custom_lineup_fragment(&custom)
                .map_err(|_| Rejection::Internal)?;
            (html, "#lineup-detail", false)
        }
        WatchlistSurface::Home | WatchlistSurface::Browse | WatchlistSurface::Detail => {
            let browse_filters = refresh_filters(filters, body);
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
            let use_oob =
                browse_filters.cursor.is_none() && matches!(saved.code, "rotated" | "skipped");
            let html = if use_oob {
                render_browse_rotate_oob(id, &view, &body.action)
            } else {
                web::render_browse(&view)
            }
            .map_err(|_| Rejection::Internal)?;
            (html, "#watchlist-browse", use_oob)
        }
    };
    if saved.notice.is_empty() {
        return Ok((markup, reswap_none));
    }
    let href = undo_href(saved);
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
    Ok((format!("{markup}{extra}"), reswap_none))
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
        loaded: body.loaded.or(filters.loaded),
        append: false,
    }
}

fn undo_href(saved: &Saved) -> String {
    saved
        .receipt
        .as_ref()
        .map(|receipt| format!("/watchlists/{}/undo", receipt.watchlist_id))
        .unwrap_or_default()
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
