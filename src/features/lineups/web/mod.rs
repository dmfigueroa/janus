mod delete;
mod editor;
mod manage;
mod payloads;
mod responses;

pub(crate) use delete::{delete_lineup_form, delete_lineup_submit};
pub(crate) use editor::{
    create_lineup_submit, edit_lineup_form, edit_lineup_submit, editor_watchlists, new_lineup_form,
};
pub(crate) use manage::{
    enable_lineup_submit, manage_lineups_page, move_lineup_submit, reorder_lineups_submit,
};

use super::view::{CustomLineupView, WatchNowView};
use super::{
    CustomLineup, Lineup, LineupPreview, LineupReference, read_lineup, read_watch_now_lineups,
};
use crate::features::PrimaryNav;
use crate::features::watchlists::Watchlists;
use crate::http::{is_htmx_request, with_api_vary};
use askama::Template;
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use responses::{WebFailure, render_html};
use serde::Deserialize;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WatchNowQuery {
    lineup: Option<String>,
}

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
    Query(query): Query<WatchNowQuery>,
    headers: HeaderMap,
) -> Result<Response, WebFailure> {
    let lineups = read_watch_now_lineups(&lists).await.map_err(|error| {
        WebFailure::internal("Watch Now failed", error, "Unable to load Watch Now.")
    })?;
    let selected = query.lineup.or_else(|| {
        let is_refresh = headers
            .get("hx-trigger")
            .and_then(|value| value.to_str().ok())
            == Some("watch-now-refresh");
        is_refresh.then(|| current_url_lineup(&headers)).flatten()
    });
    let view = WatchNowView::from_lineups_for(&lineups, selected.as_deref());
    let html = if is_htmx_request(&headers) {
        render_html(
            &WatchNowFragment { view: &view },
            "Watch Now fragment render failed",
            "Unable to load Watch Now.",
        )?
    } else {
        render_html(
            &WatchNowPage {
                view: &view,
                nav: PrimaryNav::watch(),
            },
            "Watch Now render failed",
            "Unable to load Watch Now.",
        )?
    };
    Ok(with_api_vary(html.into_response()))
}

pub(crate) async fn custom_lineup_page(
    State(lists): State<Watchlists>,
    Path(raw_id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, WebFailure> {
    let lineup_id = parse_positive_id(&raw_id).ok_or_else(WebFailure::not_found)?;
    let lineup = read_lineup(&lists, LineupReference::Custom(lineup_id))
        .await
        .map_err(|error| {
            WebFailure::internal(
                "Lineup read failed",
                error,
                "Unable to load lineup. Please try again.",
            )
        })?;
    let Some(Lineup::Custom(custom)) = lineup else {
        return Err(WebFailure::not_found());
    };
    let view = CustomLineupView::from_lineup(&custom);
    let html = if is_htmx_request(&headers) {
        render_html(
            &CustomLineupShell { view: &view },
            "Lineup shell render failed",
            "Unable to load lineup. Please try again.",
        )?
    } else {
        render_html(
            &CustomLineupPage {
                view: &view,
                nav: PrimaryNav::none(),
            },
            "Lineup page render failed",
            "Unable to load lineup. Please try again.",
        )?
    };
    Ok(with_api_vary(html.into_response()))
}

pub(crate) fn render_watch_now_fragment(
    lineups: &[LineupPreview],
    headers: &HeaderMap,
) -> Result<String, askama::Error> {
    let selected = current_url_lineup(headers);
    let view = WatchNowView::from_lineups_for(lineups, selected.as_deref());
    WatchNowFragment { view: &view }.render()
}

fn current_url_lineup(headers: &HeaderMap) -> Option<String> {
    let raw_url = headers.get("hx-current-url")?.to_str().ok()?;
    let query = raw_url.split_once('?')?.1.split('#').next()?;
    form_urlencoded::parse(query.as_bytes())
        .find(|(name, _)| name == "lineup")
        .map(|(_, value)| value.into_owned())
}

pub(crate) fn render_custom_lineup_fragment(
    lineup: &CustomLineup,
) -> Result<String, askama::Error> {
    let view = CustomLineupView::from_lineup(lineup);
    CustomLineupFragment { view: &view }.render()
}

pub(super) fn parse_positive_id(raw: &str) -> Option<i64> {
    raw.bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| raw.parse::<i64>().ok().filter(|&id| id > 0))
        .flatten()
}
