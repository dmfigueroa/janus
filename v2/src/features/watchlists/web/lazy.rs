use super::super::Watchlists;
use super::super::browse::{BrowseCard, BrowseView};
use super::{Failure, failure};
use askama::Template;
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::Html,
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
