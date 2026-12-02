mod delete;
mod editor;
mod manage;
mod payloads;
mod responses;

pub(crate) use delete::{delete_lineup_form, delete_lineup_submit};
pub(crate) use editor::{
    create_lineup_submit, edit_lineup_form, edit_lineup_submit, new_lineup_form,
};
pub(crate) use manage::{enable_lineup_submit, manage_lineups_page, reorder_lineups_submit};

use super::view::{CustomLineupView, WatchNowView};
use super::{CustomLineup, Lineup, LineupReference, read_lineup, read_lineups};
use crate::features::PrimaryNav;
use crate::features::watchlists::Watchlists;
use crate::http::{is_htmx_request, with_api_vary};
use askama::Template;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
};

pub(super) type Failure = (StatusCode, &'static str);

#[derive(Template)]
#[template(path = "watch-now.html")]
struct WatchNowPage<'a> {
    view: &'a WatchNowView,
    nav: PrimaryNav,
}

#[derive(Template)]
#[template(path = "watch-now-list.html")]
struct WatchNowFragment<'a> {
    view: &'a WatchNowView,
}

#[derive(Template)]
#[template(path = "lineup-detail.html")]
struct CustomLineupPage<'a> {
    view: &'a CustomLineupView,
    nav: PrimaryNav,
}

#[derive(Template)]
#[template(path = "lineup-detail-shell.html")]
struct CustomLineupShell<'a> {
    view: &'a CustomLineupView,
}

#[derive(Template)]
#[template(path = "lineup-detail-list.html")]
struct CustomLineupFragment<'a> {
    view: &'a CustomLineupView,
}

pub(crate) async fn watch_now_page(
    State(lists): State<Watchlists>,
) -> Result<Html<String>, Failure> {
    let lineups = read_lineups(&lists).await.map_err(|error| {
        eprintln!("Watch Now failed: {error}");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Unable to load Watch Now.",
        )
    })?;
    let view = WatchNowView::from_lineups(&lineups);
    WatchNowPage {
        view: &view,
        nav: PrimaryNav::watch(),
    }
    .render()
    .map(Html)
    .map_err(|error| {
        eprintln!("Watch Now render failed: {error}");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Unable to load Watch Now.",
        )
    })
}

pub(crate) async fn custom_lineup_page(
    State(lists): State<Watchlists>,
    Path(raw_id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, Failure> {
    let lineup_id =
        parse_positive_id(&raw_id).ok_or((StatusCode::NOT_FOUND, "Lineup not found"))?;
    let lineup = read_lineup(&lists, LineupReference::Custom(lineup_id))
        .await
        .map_err(|error| {
            eprintln!("Lineup read failed for {lineup_id}: {error}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to load lineup. Please try again.",
            )
        })?;
    let Some(Lineup::Custom(custom)) = lineup else {
        return Err((StatusCode::NOT_FOUND, "Lineup not found"));
    };
    let view = CustomLineupView::from_lineup(&custom);
    let rendered = if is_htmx_request(&headers) {
        CustomLineupShell { view: &view }.render()
    } else {
        CustomLineupPage {
            view: &view,
            nav: PrimaryNav::none(),
        }
        .render()
    };
    rendered
        .map(|html| with_api_vary(Html(html).into_response()))
        .map_err(|error| {
            eprintln!("Lineup render failed for {lineup_id}: {error}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to load lineup. Please try again.",
            )
        })
}

pub(crate) fn render_watch_now_fragment(lineups: &[Lineup]) -> Result<String, askama::Error> {
    let view = WatchNowView::from_lineups(lineups);
    WatchNowFragment { view: &view }.render()
}

pub(crate) fn render_custom_lineup_fragment(
    lineup: &CustomLineup,
) -> Result<String, askama::Error> {
    let view = CustomLineupView::from_lineup(lineup);
    CustomLineupFragment { view: &view }.render()
}

pub(super) fn parse_positive_id(raw: &str) -> Option<i64> {
    if !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    raw.parse::<i64>().ok().filter(|id| *id > 0)
}
