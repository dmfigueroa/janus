use super::super::destination::{ListChoice, filter_choices, last_added_choices};
use super::respond::{render, vary};
use crate::AppState;
use crate::http::ResponseFormat;
use askama::Template;
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WatchlistFilterQuery {
    q: String,
    watchlist_id: Option<i64>,
    anticipated_id: Option<i64>,
    scope: String,
}

#[derive(Template)]
#[template(path = "search-watchlist-options.html")]
struct SearchWatchlistOptions<'a> {
    watchlists: &'a [ListChoice],
    selected_id: &'a Option<i64>,
    anticipated_id: &'a Option<i64>,
    options_id: &'a str,
    label_id: &'a str,
}

pub(crate) async fn watchlists(
    State(state): State<AppState>,
    format: ResponseFormat,
    Query(query): Query<WatchlistFilterQuery>,
) -> Response {
    let summaries = match state.lists.records().await {
        Ok(summaries) => summaries,
        Err(error) => {
            eprintln!("Search watchlist filter failed: {error}");
            return vary(
                format,
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Unable to load watchlists. Please try again.",
                )
                    .into_response(),
            );
        }
    };
    let filtered = filter_choices(last_added_choices(&summaries), &query.q);
    let (options_id, label_id) = if query.scope == "custom" {
        ("custom-watchlist-options", "custom-watchlist-field-label")
    } else {
        ("search-watchlist-options", "search-watchlist-field-label")
    };
    render(
        format,
        SearchWatchlistOptions {
            watchlists: &filtered,
            selected_id: &query.watchlist_id,
            anticipated_id: &query.anticipated_id,
            options_id,
            label_id,
        },
    )
}
