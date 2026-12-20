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

async fn finish(
    lists: Watchlists,
    id: i64,
    filters: ListFilters,
    body: LifecycleBody,
    headers: HeaderMap,
    format: ResponseFormat,
    result: Result<Saved, Rejection>,
) -> Response {
    match result {
        Ok(saved) => respond(lists, id, filters, body, headers, format, saved).await,
        Err(rejection) => reject(rejection, &body, &headers, format),
    }
}

fn parse_card_action(body: &LifecycleBody) -> Result<(i64, CardAction, &'static str), Rejection> {
    let item_id = body
        .item_id
        .ok_or(Rejection::BadRequest("itemId is required."))?;
    let (action, name) = match body.action.as_str() {
        "watched" => (CardAction::Watched, "watched"),
        "skip" => (CardAction::Skip, "skip"),
        _ => return Err(Rejection::BadRequest("action must be watched or skip.")),
    };
    Ok((item_id, action, name))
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
        Saved::plain(
            "resumed",
            "Watchlist resumed.",
            "Watchlist returned to rotation.",
        ),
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
        Ok(SkipOutcome::Paused) => Err(Rejection::Conflict(
            "validation_error",
            "Paused watchlists cannot be skipped.",
        )),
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
        Ok((item_id, action, action_name)) => {
            match lists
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
                        CardAction::Watched => {
                            format!("Marked {} watched", browse::next_item_label(&item))
                        }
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
                            previous_position: receipt
                                .previous_position
                                .clone()
                                .unwrap_or_default(),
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
                    })
                }
                Ok(RotateOutcome::Inactive) => Err(Rejection::Conflict(
                    "inactive",
                    "This watchlist is no longer active.",
                )),
                Ok(RotateOutcome::Stale) => Err(Rejection::Conflict(
                    "stale",
                    "The next item changed. Refresh and try again.",
                )),
                Err(error) => {
                    eprintln!("Card rotation failed for watchlist {id}, item {item_id}: {error}");
                    Err(Rejection::Internal)
                }
            }
        }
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
        Ok(_) if body.applied_position.is_empty() => {
            Err(Rejection::BadRequest("appliedPosition is required."))
        }
        Ok((item_id, action, _)) => {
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
                Ok(UndoOutcome::Restored) => Ok(Saved::plain(
                    "restored",
                    "Watchlist card undone.",
                    "Undone.",
                )),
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
