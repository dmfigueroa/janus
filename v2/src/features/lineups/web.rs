use super::view::{CustomLineupView, WatchNowView};
use super::{CustomLineup, Lineup, LineupReference, read_lineup, read_lineups};
use crate::features::PrimaryNav;
use crate::features::watchlists::Watchlists;
use askama::Template;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::Html,
};

type Failure = (StatusCode, &'static str);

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
) -> Result<Html<String>, Failure> {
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
    CustomLineupPage {
        view: &view,
        nav: PrimaryNav::none(),
    }
    .render()
    .map(Html)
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

fn parse_positive_id(raw: &str) -> Option<i64> {
    if !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    raw.parse::<i64>().ok().filter(|id| *id > 0)
}
