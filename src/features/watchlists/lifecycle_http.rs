use super::browse::{self, BrowseFilters, BrowseLoadError, BrowseView};
use super::lifecycle::*;
use super::web::{self, ListFilters};
use super::{WatchlistSurface, Watchlists};
use crate::features::lineups;
use crate::http::*;
use axum::{
    extract::*,
    http::{HeaderMap, StatusCode},
    response::*,
};
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) const PAUSE: u8 = 0;
pub(crate) const RESUME: u8 = 1;
pub(crate) const SKIP: u8 = 2;
pub(crate) const ROTATE: u8 = 3;
pub(crate) const UNDO: u8 = 4;

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct LifecycleBody {
    surface: String,
    lineup_id: String,
    query: String,
    cursor: String,
    item_id: Option<i64>,
    action: String,
    previous_position: Option<String>,
    applied_position: String,
    loaded: Option<String>,
}

struct Saved {
    code: &'static str,
    message: String,
    item_id: Option<i64>,
    receipt: Option<(i64, Value)>,
    notice: String,
    undo: Option<(i64, &'static str, String, String)>,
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

pub(crate) async fn handle<const OP: u8>(
    State(lists): State<Watchlists>,

    Path(id): Path<i64>,

    Query(filters): Query<ListFilters>,

    format: ResponseFormat,

    headers: HeaderMap,

    FormOrJson(body): FormOrJson<LifecycleBody>,
) -> Response {
    let log_err = |ctx: &str, error: sea_orm::DbErr| {
        eprintln!("{ctx} failed for watchlist {id}: {error}");
        Rejection::Internal
    };
    let result = match OP {
        PAUSE => match lists.pause_watchlist(id).await.map_err(|error| log_err("Pause", error)) {
            Ok(LifecycleOutcome::Updated) => Ok(Saved::plain(
                "paused",
                "Watchlist paused.",
                "Watchlist paused. Removed from active rotation. Find it under Paused.",
            )),
            Ok(LifecycleOutcome::NotFound) => Err(Rejection::NotFound),
            Err(rejection) => Err(rejection),
        },
        RESUME => match lists.resume_watchlist(id).await.map_err(|error| log_err("Resume", error)) {
            Ok(LifecycleOutcome::Updated) => {
                Ok(Saved::plain("resumed", "Watchlist resumed.", "Watchlist returned to rotation."))
            }
            Ok(LifecycleOutcome::NotFound) => Err(Rejection::NotFound),
            Err(rejection) => Err(rejection),
        },
        SKIP => match lists.skip_watchlist(id).await.map_err(|error| log_err("Skip", error)) {
            Ok(SkipOutcome::Skipped) => Ok(Saved::plain("skipped", "Watchlist skipped.", "")),
            Ok(SkipOutcome::NotFound) => Err(Rejection::NotFound),
            Ok(SkipOutcome::Paused) => {
                Err(Rejection::Conflict("validation_error", "Paused watchlists cannot be skipped."))
            }
            Err(rejection) => Err(rejection),
        },
        ROTATE => match parse_card_action(&body) {
            Err(rejection) => Err(rejection),
            Ok((item_id, action, action_name)) => {
                match lists
                    .rotate_card(RotateCard { watchlist_id: id, item_id, action })
                    .await
                    .map_err(|error| log_err("Card rotation", error))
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
                            undo: Some((
                                item_id,
                                action_name,
                                receipt.previous_position.clone().unwrap_or_default(),
                                receipt.applied_position.clone(),
                            )),
                            receipt: Some((
                                id,
                                json!({
                                    "watchlistId": id, "itemId": item_id, "action": action_name,
                                    "previousPosition": receipt.previous_position, "appliedPosition": receipt.applied_position,
                                }),
                            )),
                        })
                    }
                    Ok(RotateOutcome::Inactive) => {
                        Err(Rejection::Conflict("inactive", "This watchlist is no longer active."))
                    }
                    Ok(RotateOutcome::Stale) => {
                        Err(Rejection::Conflict("stale", "The next item changed. Refresh and try again."))
                    }
                    Err(rejection) => Err(rejection),
                }
            }
        },
        _ => match parse_card_action(&body) {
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
                match lists.undo_card(receipt).await.map_err(|error| log_err("Card undo", error)) {
                    Ok(UndoOutcome::Restored) => Ok(Saved::plain("restored", "Watchlist card undone.", "Undone.")),
                    Ok(UndoOutcome::Unavailable) => Err(Rejection::Conflict(
                        "unavailable",
                        "This watchlist changed since that action. Undo is no longer available.",
                    )),
                    Err(rejection) => Err(rejection),
                }
            }
        },
    };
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
            let (custom, has_more) =
                lineups::read_custom_lineup_eligible_page(lists, lineup_id, 0, lineups::CUSTOM_LINEUP_PAGE_SIZE)
                    .await
                    .map_err(|error| {
                        eprintln!("Lineup lifecycle refresh failed for {lineup_id}: {error}");
                        Rejection::Internal
                    })?
                    .ok_or(Rejection::NotFound)?;
            let next_offset = has_more.then_some(custom.eligible_watchlists.len());
            (
                lineups::web::render_custom_lineup_fragment(&custom, next_offset).map_err(|_| Rejection::Internal)?,
                "#lineup-detail",
            )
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
    let undo = saved.undo.as_ref().map(|(item_id, action_name, previous_position, applied_position)| UndoNotice {
        href: &href,
        target,
        surface: surface.as_str(),
        lineup_id: &body.lineup_id,
        query: &body.query,
        cursor: &body.cursor,
        item_id: *item_id,
        action_name,
        previous_position,
        applied_position,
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
        return htmx_error_response(status, message);
    }
    let mut payload = json!({ "success": false, "code": code, "message": message });
    if let Some(item_id) = body.item_id {
        payload["watchlistItemId"] = json!(item_id);
    }
    json_response(status, payload)
}
