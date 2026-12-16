use super::{Failure, Filters, failure};
use crate::features::watchlists::{TimelineView, Watchlists};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::Html,
};

pub async fn select_focus(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    headers: HeaderMap,
    Query(filters): Query<Filters>,
) -> Result<Html<String>, Failure> {
    let mut filters = filters.timeline(&headers);
    let previous_focus = filters.focus;
    filters.focus = Some(item_id);
    let normalized_query = filters.query.trim().to_ascii_lowercase();
    let snapshot = lists
        .focus_snapshot(
            watchlist_id,
            item_id,
            previous_focus,
            &normalized_query,
            filters.unwatched,
        )
        .await
        .map_err(failure)?
        .ok_or((StatusCode::NOT_FOUND, "Watchlist not found"))?;
    TimelineView::render_focus_snapshot(&snapshot, &filters, previous_focus)
        .map(Html)
        .map_err(failure)
}
