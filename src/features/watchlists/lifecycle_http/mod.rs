mod response;

use super::Watchlists;
use super::browse;
use super::lifecycle::{
    CardAction, CardReceipt, LifecycleOutcome, RotateCard, RotateOutcome, RotatedCard, SkipOutcome,
    UndoOutcome,
};
use super::web::ListFilters;
use crate::http::{FormOrJson, ResponseFormat};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    response::Response,
};
use response::{Rejection, Saved, StoredUndo, reject, respond};
use serde::Deserialize;
use serde_json::json;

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

pub(crate) async fn pause(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    Query(filters): Query<ListFilters>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(body): FormOrJson<LifecycleBody>,
) -> Response {
    match lists.pause_watchlist(id).await {
        Ok(LifecycleOutcome::Updated) => {
            respond(
                lists,
                id,
                filters,
                body,
                headers,
                format,
                Saved::plain(
                    "paused",
                    "Watchlist paused.",
                    "Watchlist paused. Removed from active rotation. Find it under Paused.",
                ),
            )
            .await
        }
        Ok(LifecycleOutcome::NotFound) => reject(Rejection::NotFound, &body, &headers, format),
        Err(error) => {
            eprintln!("Pause failed for watchlist {id}: {error}");
            reject(Rejection::Internal, &body, &headers, format)
        }
    }
}

pub(crate) async fn resume(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    Query(filters): Query<ListFilters>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(body): FormOrJson<LifecycleBody>,
) -> Response {
    match lists.resume_watchlist(id).await {
        Ok(LifecycleOutcome::Updated) => {
            respond(
                lists,
                id,
                filters,
                body,
                headers,
                format,
                Saved::plain(
                    "resumed",
                    "Watchlist resumed.",
                    "Watchlist returned to rotation.",
                ),
            )
            .await
        }
        Ok(LifecycleOutcome::NotFound) => reject(Rejection::NotFound, &body, &headers, format),
        Err(error) => {
            eprintln!("Resume failed for watchlist {id}: {error}");
            reject(Rejection::Internal, &body, &headers, format)
        }
    }
}

pub(crate) async fn skip(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    Query(filters): Query<ListFilters>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(body): FormOrJson<LifecycleBody>,
) -> Response {
    match lists.skip_watchlist(id).await {
        Ok(SkipOutcome::Skipped) => {
            respond(
                lists,
                id,
                filters,
                body,
                headers,
                format,
                Saved::plain("skipped", "Watchlist skipped.", ""),
            )
            .await
        }
        Ok(SkipOutcome::NotFound) => reject(Rejection::NotFound, &body, &headers, format),
        Ok(SkipOutcome::Paused) => reject(
            Rejection::Conflict("validation_error", "Paused watchlists cannot be skipped."),
            &body,
            &headers,
            format,
        ),
        Err(error) => {
            eprintln!("Skip failed for watchlist {id}: {error}");
            reject(Rejection::Internal, &body, &headers, format)
        }
    }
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
    let Some((action, action_name)) = parse_action(&body.action) else {
        return reject(
            Rejection::BadRequest("action must be watched or skip."),
            &body,
            &headers,
            format,
        );
    };
    let saved = match lists
        .rotate_card(RotateCard {
            watchlist_id: id,
            item_id,
            action,
        })
        .await
    {
        Ok(RotateOutcome::Applied(RotatedCard {
            receipt,
            item,
            watchlist_name,
        })) => {
            let notice = match action {
                CardAction::Watched => format!("Marked {} watched", browse::next_item_label(&item)),
                CardAction::Skip => format!("{watchlist_name} moved to back of rotation"),
            };
            Saved {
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
                        "watchlistId": id,
                        "itemId": item_id,
                        "action": action_name,
                        "previousPosition": receipt.previous_position,
                        "appliedPosition": receipt.applied_position,
                    }),
                )),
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
    let Some((action, _)) = parse_action(&body.action) else {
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
    let receipt = CardReceipt {
        watchlist_id: id,
        item_id,
        action,
        previous_position: body
            .previous_position
            .clone()
            .filter(|position| !position.is_empty()),
        applied_position: body.applied_position.clone(),
    };
    match lists.undo_card(receipt).await {
        Ok(UndoOutcome::Restored) => {
            respond(
                lists,
                id,
                filters,
                body,
                headers,
                format,
                Saved::plain("restored", "Watchlist card undone.", "Undone."),
            )
            .await
        }
        Ok(UndoOutcome::Unavailable) => reject(
            Rejection::Conflict(
                "unavailable",
                "This watchlist changed since that action. Undo is no longer available.",
            ),
            &body,
            &headers,
            format,
        ),
        Err(error) => {
            eprintln!("Card undo failed for watchlist {id}, item {item_id}: {error}");
            reject(Rejection::Internal, &body, &headers, format)
        }
    }
}

fn parse_action(value: &str) -> Option<(CardAction, &'static str)> {
    match value {
        "watched" => Some((CardAction::Watched, "watched")),
        "skip" => Some((CardAction::Skip, "skip")),
        _ => None,
    }
}
