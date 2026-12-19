mod detail;
mod focus;
mod form;
mod item;
mod lazy;
mod reorder;
mod view;
mod watched;

pub use detail::detail;
pub use focus::select_focus;
pub use form::{create, update};
pub use item::{edit_item, edit_item_form, poster_preview};
pub use lazy::{card_menu, item_details, item_menu, section_cards, watched_run};
pub use reorder::reorder;
pub use view::set_view;
pub use watched::set_item_watched;

use super::Watchlists;
use super::browse::BrowseView;
use super::dialog::WatchlistForm;
use super::timeline::{TimelineFilters, TimelineMode, TimelineView};
use crate::http::{Representation, ResponseFormat, with_api_vary};
use askama::Template;
use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Filters {
    #[serde(default)]
    query: String,
    #[serde(default = "default_unwatched")]
    unwatched: bool,
    focus: Option<i64>,
    expand: Option<i64>,
    after: Option<i64>,
    view: Option<TimelineMode>,
}

fn default_unwatched() -> bool {
    TimelineFilters::default().unwatched
}

impl Filters {
    fn timeline(self, headers: &HeaderMap) -> TimelineFilters {
        let mut filters = TimelineFilters::new(self.query, self.unwatched);
        filters.focus = self.focus;
        filters.mode = view::resolve_mode(self.view, headers);
        filters
    }
}

type Failure = (StatusCode, &'static str);

fn failure(error: impl std::fmt::Display) -> Failure {
    eprintln!("Watchlist read failed: {error}");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "Unable to load watchlist. Please try again.",
    )
}

async fn load_timeline(
    lists: &Watchlists,
    id: i64,
    filters: TimelineFilters,
    expanded_item_ids: &[i64],
) -> Result<TimelineView, Failure> {
    let use_initial_limit = !filters.mode.is_reel()
        && filters.query.trim().is_empty()
        && filters.focus.is_none()
        && expanded_item_ids.is_empty();
    let snapshot = if use_initial_limit {
        lists
            .initial_snapshot(id, super::timeline::INITIAL_ROWS as u64)
            .await
    } else {
        lists.snapshot(id).await
    }
    .map_err(failure)?
    .ok_or((StatusCode::NOT_FOUND, "Watchlist not found"))?;
    Ok(TimelineView::with_expanded(
        &snapshot,
        &filters,
        expanded_item_ids,
    ))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ListFilters {
    #[serde(default)]
    pub(crate) query: String,
    pub(crate) cursor: Option<String>,
}

#[derive(Template)]
#[template(path = "watchlists.html")]
struct ListPage<'a> {
    view: &'a BrowseView,
    form: &'a WatchlistForm,
    nav: crate::features::PrimaryNav,
}

#[derive(Template)]
#[template(path = "watchlist-browse.html")]
struct BrowseFragment<'a> {
    view: &'a BrowseView,
}

pub(crate) fn render_browse(view: &BrowseView) -> Result<String, askama::Error> {
    BrowseFragment { view }.render()
}

pub async fn list(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    Query(filters): Query<ListFilters>,
) -> Result<Response, Failure> {
    use super::browse::{BrowseFilters, BrowseLoadError, BrowseView};
    let filters = BrowseFilters {
        query: filters.query,
        cursor: filters.cursor,
    };
    let view = BrowseView::load(&lists, &filters)
        .await
        .map_err(|error| match error {
            BrowseLoadError::InvalidCursor => (
                StatusCode::BAD_REQUEST,
                "Unable to load this page. Return to /watchlists and try again.",
            ),
            BrowseLoadError::Database(error) => failure(error),
        })?;
    let representation = format.representation();
    let form = WatchlistForm::create();
    format
        .respond(&view, async {
            match representation {
                Representation::Html => BrowseFragment { view: &view }.render(),
                Representation::Page | Representation::Json => ListPage {
                    view: &view,
                    form: &form,
                    nav: crate::features::PrimaryNav::lists(),
                }
                .render(),
            }
            .map(Html)
            .map_err(failure)
        })
        .await
}

fn json_response(status: StatusCode, body: serde_json::Value) -> Response {
    let mut response = Json(body).into_response();
    *response.status_mut() = status;
    with_api_vary(response)
}
