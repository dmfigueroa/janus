use super::super::browse::{BrowseCard, BrowseView};
use super::super::timeline::{TimelineMode, TimelineView};
use super::super::{RemovalLabels, Watchlists, move_web};
use super::{Failure, default_unwatched, failure, view};
use askama::Template;
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{Html, Response},
};
use serde::Deserialize;

#[derive(Template)]
#[template(path = "watchlist-section-cards.html")]
struct SectionCardsTemplate {
    cards: Vec<BrowseCard>,
}

pub async fn section_cards(
    State(lists): State<Watchlists>,
    Path(section): Path<String>,
) -> Result<Html<String>, Failure> {
    let summaries = lists.all_summaries().await.map_err(failure)?;
    let cards = BrowseView::section_cards(&summaries, &section)
        .ok_or((StatusCode::NOT_FOUND, "Watchlist section not found"))?;
    SectionCardsTemplate { cards }
        .render()
        .map(Html)
        .map_err(failure)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardMenuQuery {
    #[serde(default)]
    surface: String,
    #[serde(default)]
    menu_id: String,
    #[serde(default)]
    lineup_id: String,
    #[serde(default)]
    query: String,
    #[serde(default)]
    cursor: String,
}

struct CardMenuView {
    id: i64,
    menu_id: String,
    surface: &'static str,
    target: &'static str,
    lineup_id: String,
    query: String,
    cursor: String,
    can_skip: bool,
    paused: bool,
}

#[derive(Template)]
#[template(path = "watchlist-card-menu.html")]
struct CardMenuTemplate {
    card: CardMenuView,
}

fn surface_target(surface: &str) -> Option<(&'static str, &'static str)> {
    match surface {
        "browse" => Some(("browse", "#watchlist-browse")),
        "watch-now" => Some(("watch-now", "#watch-now")),
        "lineup" => Some(("lineup", "#lineup-detail")),
        _ => None,
    }
}

pub async fn card_menu(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    Query(params): Query<CardMenuQuery>,
) -> Result<Html<String>, Failure> {
    let (surface, target) = surface_target(params.surface.trim())
        .ok_or((StatusCode::BAD_REQUEST, "Unknown card menu surface"))?;
    let detail = lists
        .detail(id)
        .await
        .map_err(failure)?
        .ok_or((StatusCode::NOT_FOUND, "Watchlist not found"))?;
    let summary = &detail.watchlist;
    let menu_id = if params.menu_id.trim().is_empty() {
        format!("card-menu-{id}-{surface}")
    } else {
        params.menu_id
    };
    let card = CardMenuView {
        id,
        menu_id,
        surface,
        target,
        lineup_id: params.lineup_id,
        query: params.query,
        cursor: params.cursor,
        can_skip: summary.eligible() && summary.stats.next_unwatched.is_some(),
        paused: summary.is_paused(),
    };
    CardMenuTemplate { card }
        .render()
        .map(Html)
        .map_err(failure)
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

#[derive(Template)]
#[template(path = "timeline-item-menu.html")]
struct ItemMenuTemplate {
    item: ItemMenuView,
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
        has_parent: stored
            .parent_id
            .as_deref()
            .is_some_and(|parent_id| !parent_id.is_empty()),
        remove: RemovalLabels::for_media_type(stored.media_type),
        move_parent: move_web::parent_label(stored.media_type),
    };
    ItemMenuTemplate { item }
        .render()
        .map(Html)
        .map_err(failure)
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
    TimelineView::render_item_details(&stored)
        .map(Html)
        .map_err(failure)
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
    let detail = lists
        .detail(watchlist_id)
        .await
        .map_err(failure)?
        .ok_or((StatusCode::NOT_FOUND, "Watchlist not found"))?;
    let mode = view::resolve_mode(params.view, &headers);
    let html = TimelineView::render_watched_run(&detail, &params.query, params.start, mode)
        .map_err(failure)?
        .ok_or((StatusCode::NOT_FOUND, "Watched run not found"))?;
    Ok(view::cookie_vary_html(html))
}
