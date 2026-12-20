mod detail;
mod form;
mod item;
mod lazy;
mod watched;

pub use detail::{detail, select_focus, set_view};
pub use form::{create, delete_watchlist_form, delete_watchlist_submit, update};
pub use item::{edit_item, edit_item_form, poster_preview};
pub use lazy::{card_menu, item_details, item_menu, section_cards, watched_run};
pub use watched::set_item_watched;

use super::Watchlists;
use super::browse::{BrowseFilters, BrowseLoadError, BrowseView};
use super::dialog::WatchlistForm;
use super::reorder::{Reorder, ReorderFailure, ReorderOutcome, ReorderPosition};
use super::timeline::{TimelineFilters, TimelineMode, TimelineView};
use crate::http::{FormOrJson, Representation, ResponseFormat, tpl};
use askama::Template;
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{Html, Response},
};
use serde::Deserialize;
use serde_json::json;

tpl!(ListPage<'a>, "watchlists.html", view: &'a BrowseView, form: &'a WatchlistForm, nav: crate::features::PrimaryNav);
tpl!(BrowseFragment<'a>, "watchlist-browse.html", view: &'a BrowseView);
tpl!(BrowseChunkFragment<'a>, "watchlist-browse-chunk.html", view: &'a BrowseView, loaded_count: usize);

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
        filters.mode = detail::resolve_mode(self.view, headers);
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
    expanded: &[i64],
) -> Result<TimelineView, Failure> {
    let use_initial = !filters.mode.is_reel()
        && filters.query.trim().is_empty()
        && filters.focus.is_none()
        && expanded.is_empty();
    let snapshot = if use_initial {
        lists
            .initial_snapshot(id, super::timeline::INITIAL_ROWS as u64)
            .await
    } else {
        lists.snapshot(id).await
    }
    .map_err(failure)?
    .ok_or((StatusCode::NOT_FOUND, "Watchlist not found"))?;
    Ok(TimelineView::with_expanded(&snapshot, &filters, expanded))
}

pub(crate) fn parse_loaded(raw: Option<&str>) -> Option<usize> {
    raw.and_then(|v| v.trim().parse().ok())
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ListFilters {
    #[serde(default)]
    pub(crate) query: String,
    pub(crate) cursor: Option<String>,
    #[serde(default)]
    pub(crate) append: bool,
    pub(crate) loaded: Option<String>,
}

pub(crate) fn render_browse(view: &BrowseView) -> Result<String, askama::Error> {
    BrowseFragment { view }.render()
}

pub async fn list(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    Query(filters): Query<ListFilters>,
) -> Result<Response, Failure> {
    let (append, loaded) = (filters.append, parse_loaded(filters.loaded.as_deref()));
    let browse = BrowseFilters {
        query: filters.query,
        cursor: filters.cursor,
        loaded,
        append,
    };
    let view = BrowseView::load(&lists, &browse)
        .await
        .map_err(|error| match error {
            BrowseLoadError::InvalidCursor => (
                StatusCode::BAD_REQUEST,
                "Unable to load this page. Return to /watchlists and try again.",
            ),
            BrowseLoadError::Database(error) => failure(error),
        })?;
    let rep = format.representation();
    let form = WatchlistForm::create();
    format
        .respond(&view, async {
            match rep {
                Representation::Html if append => BrowseChunkFragment {
                    view: &view,
                    loaded_count: loaded.unwrap_or(0).saturating_add(view.loaded_count()),
                }
                .render(),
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
    FormOrJson(req): FormOrJson<ReorderRequest>,
) -> Result<Response, Failure> {
    let mut filters = filters.timeline(&headers);
    filters.focus = req.focus.or(filters.focus);
    let moved_item_id = req.moved_item_id;
    let outcome = if req.moved_item_id == req.reference_item_id {
        let f = ReorderFailure::InvalidReorder;
        Err((f.code(), f.message()))
    } else {
        match req.position.as_str() {
            "before" | "after" => {
                let position = if req.position == "before" {
                    ReorderPosition::Before
                } else {
                    ReorderPosition::After
                };
                match lists
                    .reorder(
                        id,
                        Reorder {
                            moved_item_id,
                            reference_item_id: req.reference_item_id,
                            position,
                        },
                    )
                    .await
                {
                    Ok(ReorderOutcome::Reordered) => Ok(()),
                    Ok(ReorderOutcome::Rejected(f)) => Err((f.code(), f.message())),
                    Err(error) => {
                        eprintln!("Reorder failed for watchlist {id}: {error}");
                        Err(("internal_error", "Unable to reorder watchlist items."))
                    }
                }
            }
            _ => Err(("validation_error", "Invalid position")),
        }
    };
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
