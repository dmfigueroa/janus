use super::super::timeline::{TimelineFilters, TimelineView};
use super::super::write::{SetWatched, SetWatchedOutcome};
use super::super::{WatchedPatchSnapshot, Watchlists};
use super::{Failure, Filters, failure, json_response, load_timeline};
use crate::http::{FormOrJson, Representation, ResponseFormat, with_api_vary};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WatchedBody {
    success: bool,
    code: &'static str,
    message: &'static str,
    watchlist_id: i64,
    watchlist_item_id: i64,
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
            let changed = matches!(outcome, Ok(SetWatchedOutcome::Updated { .. }));
            let body = WatchedBody {
                success: true,
                code: "watched_updated",
                message: "Watchlist item watched state updated.",
                watchlist_id,
                watchlist_item_id: item_id,
            };
            if format.representation() == Representation::Json {
                return Ok(with_api_vary(Json(body).into_response()));
            }
            let mut timeline_filters = filters.timeline(&headers);
            let old_focus = fields.focus.or(timeline_filters.focus);
            timeline_filters.focus = old_focus;
            if timeline_filters.unwatched
                && fields.is_watched
                && timeline_filters.focus == Some(item_id)
            {
                timeline_filters.focus = None;
            }
            let response = render_watched_html(
                &lists,
                watchlist_id,
                item_id,
                timeline_filters,
                old_focus,
                changed,
            )
            .await?;
            Ok(with_api_vary(response))
        }
        Ok(SetWatchedOutcome::NotFound) => Ok(json_response(
            StatusCode::NOT_FOUND,
            serde_json::json!({
                "success": false,
                "code": "not_found",
                "message": "Item not found.",
                "watchlistId": watchlist_id,
                "watchlistItemId": item_id,
            }),
        )),
        Err(error) => {
            eprintln!(
                "Watched state update failed for watchlist {watchlist_id}, item {item_id}: {error}"
            );
            Ok(json_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                serde_json::json!({
                    "success": false,
                    "code": "internal_error",
                    "message": "Unable to update watched state.",
                    "watchlistId": watchlist_id,
                    "watchlistItemId": item_id,
                }),
            ))
        }
    }
}

async fn render_watched_html(
    lists: &Watchlists,
    watchlist_id: i64,
    item_id: i64,
    filters: TimelineFilters,
    old_focus: Option<i64>,
    changed: bool,
) -> Result<Response, Failure> {
    let patch = lists
        .watched_patch_snapshot(watchlist_id, item_id, &filters, old_focus, changed)
        .await
        .map_err(failure)?
        .ok_or((StatusCode::NOT_FOUND, "Watchlist not found"))?;
    match patch {
        WatchedPatchSnapshot::Surgical(snapshot) => {
            let html = TimelineView::render_watched_patch(&snapshot, &filters).map_err(failure)?;
            Ok(Html(html).into_response())
        }
        WatchedPatchSnapshot::FullReload => {
            let html = load_timeline(lists, watchlist_id, filters, &[])
                .await?
                .render_watched_full_reload("")
                .map_err(failure)?;
            let mut response = Html(html).into_response();
            response.headers_mut().insert(
                HeaderName::from_static("hx-retarget"),
                HeaderValue::from_static(".timeline"),
            );
            response.headers_mut().insert(
                HeaderName::from_static("hx-reswap"),
                HeaderValue::from_static("innerHTML"),
            );
            Ok(response)
        }
    }
}
