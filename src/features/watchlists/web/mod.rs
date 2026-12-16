mod focus;
mod form;
mod item;
mod lazy;
mod reorder;
mod view;

pub use focus::select_focus;
pub use form::{create, update};
pub use item::{edit_item, edit_item_form, poster_preview};
pub use lazy::{card_menu, item_details, item_menu, section_cards, watched_run};
pub use reorder::reorder;
pub use view::set_view;

use super::Watchlists;
use super::browse::BrowseView;
use super::dialog::WatchlistForm;
use super::timeline::{TimelineFilters, TimelineMode, TimelineView};
use super::write::{SetWatched, SetWatchedOutcome};
use crate::http::{FormOrJson, Representation, ResponseFormat, with_api_vary};
use askama::Template;
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
pub struct Filters {
    #[serde(default)]
    query: String,
    #[serde(default = "default_unwatched")]
    unwatched: bool,
    focus: Option<i64>,
    expand: Option<i64>,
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

pub async fn detail(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Query(filters): Query<Filters>,
) -> Result<Response, Failure> {
    let expanded: Vec<i64> = filters.expand.into_iter().collect();
    load_timeline(&lists, id, filters.timeline(&headers), &expanded)
        .await?
        .render_page()
        .map(view::cookie_vary_html)
        .map_err(failure)
}

async fn load_timeline(
    lists: &Watchlists,
    id: i64,
    filters: TimelineFilters,
    expanded_item_ids: &[i64],
) -> Result<TimelineView, Failure> {
    let detail = lists
        .detail(id)
        .await
        .map_err(failure)?
        .ok_or((StatusCode::NOT_FOUND, "Watchlist not found"))?;
    Ok(TimelineView::with_expanded(
        &detail,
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
    use super::browse::{BrowseError, BrowseFilters, BrowseView};
    let filters = BrowseFilters {
        query: filters.query,
        cursor: filters.cursor,
    };
    let summaries = lists.all_summaries().await.map_err(failure)?;
    let view = BrowseView::build(&summaries, &filters).map_err(|error| match error {
        BrowseError::InvalidCursor => (
            StatusCode::BAD_REQUEST,
            "Unable to load this page. Return to /watchlists and try again.",
        ),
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
            let body = WatchedBody {
                success: true,
                code: "watched_updated",
                message: "Watchlist item watched state updated.",
                watchlist_id,
                watchlist_item_id: item_id,
            };
            format
                .respond(&body, async {
                    let mut filters = filters.timeline(&headers);
                    filters.focus = fields.focus.or(filters.focus);
                    if filters.unwatched && fields.is_watched && filters.focus == Some(item_id) {
                        filters.focus = None;
                    }
                    load_timeline(&lists, watchlist_id, filters, &[])
                        .await?
                        .render_watched_fragment("")
                        .map(Html)
                        .map_err(failure)
                })
                .await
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
