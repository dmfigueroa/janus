use super::{Failure, Filters, failure, load_timeline};
use crate::features::watchlists::Watchlists;
use axum::{
    extract::{Path, Query, State},
    response::Html,
};

pub async fn select_focus(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    Query(filters): Query<Filters>,
) -> Result<Html<String>, Failure> {
    let mut filters = filters.timeline();
    let previous_focus = filters.focus;
    filters.focus = Some(item_id);
    load_timeline(&lists, watchlist_id, filters)
        .await?
        .render_focus(previous_focus)
        .map(Html)
        .map_err(failure)
}
