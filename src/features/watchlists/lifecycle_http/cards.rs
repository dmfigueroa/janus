use super::super::Watchlists;
use super::super::browse;
use super::super::lifecycle::{CardAction, CardReceipt, RotateCard, RotateOutcome, UndoOutcome};
use super::super::web::ListFilters;
use super::response::{reject, respond};
use super::{LifecycleBody, ReceiptBody, Rejection, Saved, StoredUndo};
use crate::http::{FormOrJson, ResponseFormat};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    response::Response,
};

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
        .map(|item| browse::next_item_label(&item));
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
        .undo_card(CardReceipt {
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

pub(super) fn card_action(value: &str) -> Option<CardAction> {
    match value {
        "watched" => Some(CardAction::Watched),
        "skip" => Some(CardAction::Skip),
        _ => None,
    }
}

pub(super) fn action_name(action: CardAction) -> &'static str {
    match action {
        CardAction::Watched => "watched",
        CardAction::Skip => "skip",
    }
}
