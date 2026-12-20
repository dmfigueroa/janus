use super::super::Watchlists;
use super::super::reorder::{Reorder, ReorderFailure, ReorderOutcome, ReorderPosition};
use super::{Failure, Filters, failure, load_timeline};
use crate::http::{FormOrJson, ResponseFormat};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    response::{Html, Response},
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReorderRequest {
    moved_item_id: i64,
    reference_item_id: i64,
    position: String,
    focus: Option<i64>,
}

pub async fn reorder(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Query(filters): Query<Filters>,
    format: ResponseFormat,
    FormOrJson(request): FormOrJson<ReorderRequest>,
) -> Result<Response, Failure> {
    let mut filters = filters.timeline(&headers);
    filters.focus = request.focus.or(filters.focus);
    let moved_item_id = request.moved_item_id;
    let outcome = run_reorder(&lists, id, request).await;
    let (body, message) = match outcome {
        Ok(()) => (json!({ "success": true }), "Order saved."),
        Err((code, message)) => (
            json!({ "success": false, "code": code, "message": message }),
            message,
        ),
    };
    format
        .respond(&body, async {
            load_timeline(&lists, id, filters, &[moved_item_id])
                .await?
                .render_fragment(message)
                .map(Html)
                .map_err(failure)
        })
        .await
}

async fn run_reorder(
    lists: &Watchlists,
    id: i64,
    request: ReorderRequest,
) -> Result<(), (&'static str, &'static str)> {
    if request.moved_item_id == request.reference_item_id {
        let failure = ReorderFailure::InvalidReorder;
        return Err((failure.code(), failure.message()));
    }
    let position = match request.position.as_str() {
        "before" => ReorderPosition::Before,
        "after" => ReorderPosition::After,
        _ => return Err(("validation_error", "Invalid position")),
    };
    let input = Reorder {
        moved_item_id: request.moved_item_id,
        reference_item_id: request.reference_item_id,
        position,
    };
    match lists.reorder(id, input).await {
        Ok(ReorderOutcome::Reordered) => Ok(()),
        Ok(ReorderOutcome::Rejected(failure)) => Err((failure.code(), failure.message())),
        Err(error) => {
            eprintln!("Reorder failed for watchlist {id}: {error}");
            Err(("internal_error", "Unable to reorder watchlist items."))
        }
    }
}
