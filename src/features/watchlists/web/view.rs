use super::super::Watchlists;
use super::super::timeline::{TimelineFilters, TimelineMode};
use super::{Failure, default_unwatched, failure, load_timeline};
use crate::http::FormOrJson;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, header},
    response::{Html, IntoResponse, Response},
};
use serde::Deserialize;

pub(crate) const VIEW_COOKIE_NAME: &str = "janus_watchlist_view";

const INDEX_COOKIE: &str = "janus_watchlist_view=index; Path=/; Max-Age=31536000; SameSite=Lax";
const REEL_COOKIE: &str = "janus_watchlist_view=reel; Path=/; Max-Age=31536000; SameSite=Lax";

pub(crate) fn resolve_mode(explicit: Option<TimelineMode>, headers: &HeaderMap) -> TimelineMode {
    explicit
        .or_else(|| mode_from_cookies(headers))
        .unwrap_or_default()
}

fn mode_from_cookies(headers: &HeaderMap) -> Option<TimelineMode> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|header_value| header_value.split(';'))
        .find_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            (name.trim() == VIEW_COOKIE_NAME)
                .then(|| TimelineMode::parse(value))
                .flatten()
        })
}

pub(crate) fn cookie_header(mode: TimelineMode) -> HeaderValue {
    match mode {
        TimelineMode::Index => HeaderValue::from_static(INDEX_COOKIE),
        TimelineMode::Reel => HeaderValue::from_static(REEL_COOKIE),
    }
}

pub(crate) fn cookie_vary_html(html: String) -> Response {
    (
        [(header::VARY, HeaderValue::from_static("Cookie"))],
        Html(html),
    )
        .into_response()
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
    let html = load_timeline(&lists, id, filters, &[])
        .await?
        .render_view_switch()
        .map_err(failure)?;
    Ok((
        [
            (header::SET_COOKIE, cookie_header(fields.view)),
            (header::VARY, HeaderValue::from_static("Cookie")),
        ],
        Html(html),
    )
        .into_response())
}
