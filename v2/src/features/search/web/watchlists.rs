//! Destination watchlist filtering for the search detail sheet.
//!
//! The server owns filtering and selection state so native radio inputs and
//! CSS `:has()` replace the former client-side combobox.

use super::super::destination::{ListChoice, last_added_choices};
use super::respond::fragment;
use crate::AppState;
use crate::features::watchlists::discovery::folded;
use askama::Template;
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WatchlistOptionsQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    watchlist_id: Option<i64>,
}

/// Destination choices after name filtering, shared by the detail sheet and
/// the filter fragment so both render from one template.
pub(super) struct WatchlistChoices {
    pub(super) selected: Option<ListChoice>,
    pub(super) matches: Vec<ListChoice>,
    pub(super) no_matches: bool,
}

pub(super) fn watchlist_choices(
    choices: Vec<ListChoice>,
    query: &str,
    selected_id: Option<i64>,
) -> WatchlistChoices {
    let mut choices = choices;
    let selected = selected_id.and_then(|id| {
        choices
            .iter()
            .position(|choice| choice.id == id)
            .map(|index| choices.remove(index))
    });
    let needle = folded(query.trim());
    let matches = choices
        .into_iter()
        .filter(|choice| needle.is_empty() || folded(&choice.name).contains(&needle))
        .collect::<Vec<_>>();
    let no_matches = matches.is_empty();
    WatchlistChoices {
        selected,
        matches,
        no_matches,
    }
}

#[derive(Template)]
#[template(path = "search-watchlist-options.html")]
pub(super) struct WatchlistOptions<'a> {
    pub(super) view: &'a WatchlistChoices,
}

pub(crate) async fn watchlist_options(
    State(state): State<AppState>,
    Query(query): Query<WatchlistOptionsQuery>,
) -> Response {
    let summaries = match state.lists.all_summaries().await {
        Ok(summaries) => summaries,
        Err(error) => {
            eprintln!("Search watchlist load failed: {error}");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to load watchlists. Please try again.",
            )
                .into_response();
        }
    };
    let choices = watchlist_choices(last_added_choices(&summaries), &query.q, query.watchlist_id);
    fragment(WatchlistOptions { view: &choices })
}
