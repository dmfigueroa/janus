use super::super::timeline::TimelineView;
use super::super::write::{SetWatched, SetWatchedOutcome};
use super::super::{WatchedPatchSnapshot, Watchlists};
use super::{Failure, Filters, failure, load_timeline};
use crate::http::{
    FormOrJson, Representation, ResponseFormat, json_response, set_header, with_api_vary,
};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchedFields {
    is_watched: bool,
    #[serde(default = "recency_enabled")]
    update_watchlist_recency: bool,
    focus: Option<i64>,
}

fn recency_enabled() -> bool {
    true
}

fn watched_json(
    status: StatusCode,
    success: bool,
    code: &str,
    message: &str,
    watchlist_id: i64,
    item_id: i64,
) -> Response {
    json_response(
        status,
        json!({
            "success": success,
            "code": code,
            "message": message,
            "watchlistId": watchlist_id,
            "watchlistItemId": item_id,
        }),
    )
}

pub async fn set_item_watched(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    headers: HeaderMap,
    Query(filters): Query<Filters>,
    format: ResponseFormat,
    FormOrJson(fields): FormOrJson<WatchedFields>,
) -> Result<Response, Failure> {
    let outcome = lists
        .set_watched(SetWatched {
            item_id,
            is_watched: fields.is_watched,
            update_watchlist_recency: fields.update_watchlist_recency,
            expect_watchlist_id: Some(watchlist_id),
        })
        .await;
    match outcome {
        Ok(SetWatchedOutcome::Updated { .. } | SetWatchedOutcome::Unchanged { .. }) => {
            if format.representation() == Representation::Json {
                return Ok(watched_json(
                    StatusCode::OK,
                    true,
                    "watched_updated",
                    "Watchlist item watched state updated.",
                    watchlist_id,
                    item_id,
                ));
            }
            let changed = matches!(outcome, Ok(SetWatchedOutcome::Updated { .. }));
            let mut timeline_filters = filters.timeline(&headers);
            let old_focus = fields.focus.or(timeline_filters.focus);
            timeline_filters.focus = old_focus;
            if timeline_filters.unwatched
                && fields.is_watched
                && timeline_filters.focus == Some(item_id)
            {
                timeline_filters.focus = None;
            }
            let patch = lists
                .watched_patch_snapshot(
                    watchlist_id,
                    item_id,
                    &timeline_filters,
                    old_focus,
                    changed,
                )
                .await
                .map_err(failure)?
                .ok_or((StatusCode::NOT_FOUND, "Watchlist not found"))?;
            let response = match patch {
                WatchedPatchSnapshot::Surgical(snapshot) => Html(
                    TimelineView::render_watched_patch(&snapshot, &timeline_filters)
                        .map_err(failure)?,
                )
                .into_response(),
                WatchedPatchSnapshot::FullReload => {
                    let html = load_timeline(&lists, watchlist_id, timeline_filters, &[])
                        .await?
                        .render_watched_full_reload("")
                        .map_err(failure)?;
                    let mut response = Html(html).into_response();
                    set_header(&mut response, "hx-retarget", ".timeline");
                    set_header(&mut response, "hx-reswap", "innerHTML");
                    response
                }
            };
            Ok(with_api_vary(response))
        }
        Ok(SetWatchedOutcome::NotFound) => Ok(watched_json(
            StatusCode::NOT_FOUND,
            false,
            "not_found",
            "Item not found.",
            watchlist_id,
            item_id,
        )),
        Err(error) => {
            eprintln!(
                "Watched state update failed for watchlist {watchlist_id}, item {item_id}: {error}"
            );
            Ok(watched_json(
                StatusCode::INTERNAL_SERVER_ERROR,
                false,
                "internal_error",
                "Unable to update watched state.",
                watchlist_id,
                item_id,
            ))
        }
    }
}
