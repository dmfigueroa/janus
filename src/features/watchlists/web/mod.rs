mod mutations;

pub use mutations::{
    create, delete_watchlist_form, delete_watchlist_submit, edit_item, edit_item_form, poster_preview,
    set_item_watched, update,
};

use super::browse::{BrowseCard, BrowseFilters, BrowseLoadError, BrowseView};
use super::dialog::WatchlistForm;
use super::reorder::{Reorder, ReorderFailure, ReorderOutcome, ReorderPosition};
use super::storage::ItemCounts;
use super::timeline::{TimelineFilters, TimelineMode, TimelineView};
use super::{ConditionalSnapshot, RemovalLabels, WatchlistRecord, WatchlistSurface, Watchlists, item_web};
use crate::http::{FormOrJson, Representation, ResponseFormat, not_modified_with_vary, tpl, with_html_etag};
use askama::Template;
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

const INDEX_COOKIE: &str = "janus_watchlist_view=index; Path=/; Max-Age=31536000; SameSite=Lax";
const REEL_COOKIE: &str = "janus_watchlist_view=reel; Path=/; Max-Age=31536000; SameSite=Lax";

tpl!(ListPage<'a>, "watchlists.html", view: &'a BrowseView, form: &'a WatchlistForm, nav: crate::features::PrimaryNav);
tpl!(BrowseFragment<'a>, "watchlist-browse.html", view: &'a BrowseView);
tpl!(BrowseChunkFragment<'a>, "watchlist-browse-chunk.html", view: &'a BrowseView, loaded_count: usize);
tpl!(SectionCardsTemplate, "watchlist-section-cards.html", cards: Vec<BrowseCard>);
tpl!(CardMenuTemplate, "watchlist-card-menu.html", card: CardMenuView);
tpl!(ItemMenuTemplate, "timeline-item-menu.html", item: ItemMenuView);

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
    pub(super) fn timeline(self, headers: &HeaderMap) -> TimelineFilters {
        let mut filters = TimelineFilters::new(self.query, self.unwatched);
        filters.focus = self.focus;
        filters.mode = resolve_mode(self.view, headers);
        filters
    }
}

pub(super) type Failure = (StatusCode, &'static str);
pub(super) fn failure(error: impl std::fmt::Display) -> Failure {
    eprintln!("Watchlist read failed: {error}");
    (StatusCode::INTERNAL_SERVER_ERROR, "Unable to load watchlist. Please try again.")
}

pub(super) async fn load_timeline(
    lists: &Watchlists,
    id: i64,
    filters: TimelineFilters,
    expanded: &[i64],
) -> Result<TimelineView, Failure> {
    let use_initial =
        !filters.mode.is_reel() && filters.query.trim().is_empty() && filters.focus.is_none() && expanded.is_empty();
    let snapshot = if use_initial {
        lists.initial_snapshot(id, super::timeline::INITIAL_ROWS as u64).await
    } else {
        lists.snapshot(id).await
    }
    .map_err(failure)?
    .ok_or((StatusCode::NOT_FOUND, "Watchlist not found"))?;
    Ok(TimelineView::with_expanded(&snapshot, &filters, expanded))
}

pub(crate) fn parse_loaded(raw: Option<&str>) -> Option<usize> {
    raw.and_then(|value| value.trim().parse().ok())
}
pub(crate) fn render_browse(view: &BrowseView) -> Result<String, askama::Error> {
    BrowseFragment { view }.render()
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

pub async fn list(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    Query(filters): Query<ListFilters>,
) -> Result<Response, Failure> {
    let (append, loaded) = (filters.append, parse_loaded(filters.loaded.as_deref()));
    let browse = BrowseFilters { query: filters.query, cursor: filters.cursor, loaded, append };
    let view = BrowseView::load(&lists, &browse).await.map_err(|error| match error {
        BrowseLoadError::InvalidCursor => {
            (StatusCode::BAD_REQUEST, "Unable to load this page. Return to /watchlists and try again.")
        }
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
                Representation::Page | Representation::Json => {
                    ListPage { view: &view, form: &form, nav: crate::features::PrimaryNav::lists() }.render()
                }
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
        Err((ReorderFailure::InvalidReorder.code(), ReorderFailure::InvalidReorder.message()))
    } else {
        match req.position.as_str() {
            "before" | "after" => {
                let position = if req.position == "before" { ReorderPosition::Before } else { ReorderPosition::After };
                match lists
                    .reorder(id, Reorder { moved_item_id, reference_item_id: req.reference_item_id, position })
                    .await
                {
                    Ok(ReorderOutcome::Reordered) => Ok(()),
                    Ok(ReorderOutcome::Rejected(failure)) => Err((failure.code(), failure.message())),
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
        Err((code, message)) => (json!({ "success": false, "code": code, "message": message }), message),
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

fn resolve_mode(explicit: Option<TimelineMode>, headers: &HeaderMap) -> TimelineMode {
    explicit
        .or_else(|| {
            headers
                .get_all(header::COOKIE)
                .iter()
                .filter_map(|value| value.to_str().ok())
                .flat_map(|value| value.split(';'))
                .find_map(|pair| {
                    let (name, value) = pair.split_once('=')?;
                    (name.trim() == "janus_watchlist_view").then(|| TimelineMode::parse(value)).flatten()
                })
        })
        .unwrap_or_default()
}
fn cookie_vary_html(html: String) -> Response {
    ([(header::VARY, HeaderValue::from_static("Cookie"))], Html(html)).into_response()
}

pub async fn detail(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Query(filters): Query<Filters>,
) -> Result<Response, Failure> {
    let (expand, after) = (filters.expand, filters.after);
    let timeline_filters = filters.timeline(&headers);
    if let Some(after) = after {
        let slice = lists
            .timeline_chunk_slice(id, &timeline_filters, after)
            .await
            .map_err(failure)?
            .ok_or((StatusCode::NOT_FOUND, "Watchlist not found"))?;
        let html = TimelineView::render_chunk_slice(&slice, &timeline_filters)
            .map_err(failure)?
            .ok_or((StatusCode::CONFLICT, "The timeline changed. Refresh the watchlist."))?;
        return Ok(cookie_vary_html(html));
    }
    let initial_rows = (!timeline_filters.mode.is_reel()
        && timeline_filters.query.trim().is_empty()
        && timeline_filters.focus.is_none()
        && expand.is_none())
    .then_some(super::timeline::INITIAL_ROWS as u64);
    let outcome = lists
        .detail_if_modified(id, headers.get(header::IF_NONE_MATCH), initial_rows, |record, counts, rev| {
            detail_etag(crate::RENDER_VERSION, record, counts, rev, &timeline_filters, expand)
        })
        .await
        .map_err(failure)?
        .ok_or((StatusCode::NOT_FOUND, "Watchlist not found"))?;
    match outcome {
        ConditionalSnapshot::NotModified { etag } => Ok(not_modified_with_vary(&etag, "Cookie")),
        ConditionalSnapshot::Snapshot { snapshot, etag } => {
            let expanded: Vec<i64> = expand.into_iter().collect();
            let html =
                TimelineView::with_expanded(&snapshot, &timeline_filters, &expanded).render_page().map_err(failure)?;
            Ok(with_html_etag(cookie_vary_html(html), &etag))
        }
    }
}

pub async fn select_focus(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    headers: HeaderMap,
    Query(filters): Query<Filters>,
) -> Result<Html<String>, Failure> {
    let mut filters = filters.timeline(&headers);
    let previous_focus = filters.focus;
    filters.focus = Some(item_id);
    let snapshot = lists
        .focus_snapshot(
            watchlist_id,
            item_id,
            previous_focus,
            &filters.query.trim().to_ascii_lowercase(),
            filters.unwatched,
        )
        .await
        .map_err(failure)?
        .ok_or((StatusCode::NOT_FOUND, "Watchlist not found"))?;
    TimelineView::render_focus_snapshot(&snapshot, &filters, previous_focus).map(Html).map_err(failure)
}

#[derive(Deserialize)]
pub struct ViewSwitchFields {
    view: TimelineMode,
    #[serde(default)]
    query: String,
    #[serde(default = "default_unwatched")]
    unwatched: bool,
    focus: Option<i64>,
}

pub async fn set_view(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    FormOrJson(fields): FormOrJson<ViewSwitchFields>,
) -> Result<Response, Failure> {
    let mut filters = TimelineFilters::new(fields.query, fields.unwatched);
    filters.focus = fields.focus;
    filters.mode = fields.view;
    let html = load_timeline(&lists, id, filters, &[]).await?.render_view_switch().map_err(failure)?;
    let cookie = HeaderValue::from_static(if fields.view == TimelineMode::Index { INDEX_COOKIE } else { REEL_COOKIE });
    Ok(([(header::SET_COOKIE, cookie), (header::VARY, HeaderValue::from_static("Cookie"))], Html(html)).into_response())
}

pub async fn section_cards(
    State(lists): State<Watchlists>,
    Path(section): Path<String>,
) -> Result<Html<String>, Failure> {
    let cards = BrowseView::load_section(&lists, &section)
        .await
        .map_err(failure)?
        .ok_or((StatusCode::NOT_FOUND, "Watchlist section not found"))?;
    SectionCardsTemplate { cards }.render().map(Html).map_err(failure)
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CardMenuQuery {
    surface: String,
    menu_id: String,
    lineup_id: String,
    query: String,
    cursor: String,
}
struct CardMenuView {
    id: i64,
    menu_id: String,
    surface: WatchlistSurface,
    target: &'static str,
    lineup_id: String,
    query: String,
    cursor: String,
    can_skip: bool,
    paused: bool,
}

pub async fn card_menu(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    Query(params): Query<CardMenuQuery>,
) -> Result<Html<String>, Failure> {
    let surface = WatchlistSurface::from_card_menu(params.surface.trim())
        .ok_or((StatusCode::BAD_REQUEST, "Unknown card menu surface"))?;
    let target = surface.card_target().ok_or((StatusCode::BAD_REQUEST, "Unknown card menu surface"))?;
    let (paused, can_skip) =
        lists.card_menu_state(id).await.map_err(failure)?.ok_or((StatusCode::NOT_FOUND, "Watchlist not found"))?;
    let menu_id =
        if params.menu_id.trim().is_empty() { format!("card-menu-{id}-{}", surface.as_str()) } else { params.menu_id };
    let card = CardMenuView {
        id,
        menu_id,
        surface,
        target,
        lineup_id: params.lineup_id,
        query: params.query,
        cursor: params.cursor,
        can_skip,
        paused,
    };
    CardMenuTemplate { card }.render().map(Html).map_err(failure)
}

#[derive(Deserialize)]
pub struct ItemMenuQuery {
    #[serde(default)]
    query: String,
    #[serde(default = "default_unwatched")]
    unwatched: bool,
}
struct ItemMenuView {
    watchlist_id: i64,
    item_id: i64,
    query: String,
    unwatched: bool,
    watched: bool,
    has_parent: bool,
    remove: RemovalLabels,
    move_parent: &'static str,
}

pub async fn item_menu(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    Query(params): Query<ItemMenuQuery>,
) -> Result<Html<String>, Failure> {
    let stored = lists
        .item(watchlist_id, item_id)
        .await
        .map_err(failure)?
        .ok_or((StatusCode::NOT_FOUND, "Watchlist item not found"))?;
    let item = ItemMenuView {
        watchlist_id,
        item_id: stored.id,
        query: params.query,
        unwatched: params.unwatched,
        watched: stored.is_watched,
        has_parent: stored.parent_id.as_deref().is_some_and(|id| !id.is_empty()),
        remove: RemovalLabels::for_media_type(stored.media_type),
        move_parent: item_web::parent_label(stored.media_type),
    };
    ItemMenuTemplate { item }.render().map(Html).map_err(failure)
}

pub async fn item_details(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
) -> Result<Html<String>, Failure> {
    let stored = lists
        .item(watchlist_id, item_id)
        .await
        .map_err(failure)?
        .ok_or((StatusCode::NOT_FOUND, "Watchlist item not found"))?;
    TimelineView::render_item_details(&stored).map(Html).map_err(failure)
}

#[derive(Deserialize)]
pub struct WatchedRunQuery {
    start: i64,
    #[serde(default)]
    query: String,
    view: Option<TimelineMode>,
}

pub async fn watched_run(
    State(lists): State<Watchlists>,
    Path(watchlist_id): Path<i64>,
    headers: HeaderMap,
    Query(params): Query<WatchedRunQuery>,
) -> Result<Response, Failure> {
    let slice = lists
        .watched_run_slice(watchlist_id, &params.query, params.start)
        .await
        .map_err(failure)?
        .ok_or((StatusCode::NOT_FOUND, "Watchlist not found"))?;
    let html = TimelineView::render_watched_run_slice(&slice, &params.query, resolve_mode(params.view, &headers))
        .map_err(failure)?
        .ok_or((StatusCode::NOT_FOUND, "Watched run not found"))?;
    Ok(cookie_vary_html(html))
}

fn detail_etag(
    render_version: &str,
    record: &WatchlistRecord,
    counts: ItemCounts,
    revision: i64,
    filters: &TimelineFilters,
    expand: Option<i64>,
) -> String {
    let payload = json!([
        "watchlist-detail-v1",
        render_version,
        record.id,
        record.name,
        record.description,
        record.item_order_mode.as_str(),
        record.paused_at,
        record.updated_at,
        record.last_watched_at,
        record.last_item_added_at,
        counts.total_items,
        counts.watched_items,
        revision,
        filters.query,
        filters.unwatched,
        filters.focus,
        expand,
        filters.mode.as_str(),
    ]);
    format!("\"{:x}\"", Sha256::digest(payload.to_string().as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::watchlists::test_record;

    #[test]
    fn detail_etag_changes_when_render_version_changes() {
        let mut watchlist = test_record(41, "Sample");
        watchlist.updated_at = Some("2026-01-01 00:00:00".to_owned());
        let counts = ItemCounts { total_items: 10, watched_items: 4 };
        let filters = TimelineFilters::default();
        assert_ne!(
            detail_etag("build-a", &watchlist, counts, 0, &filters, None),
            detail_etag("build-b", &watchlist, counts, 0, &filters, None)
        );
    }
}
