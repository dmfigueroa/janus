mod editor;
mod manage;
mod responses;

pub(crate) use editor::{
    create_lineup_submit, edit_lineup_form, edit_lineup_submit, editor_watchlists, new_lineup_form,
};
pub(crate) use manage::{
    enable_lineup_submit, manage_lineups_page, move_lineup_submit, reorder_lineups_submit,
};
use responses::*;

use super::manage_view::LineupDeleteView;
use super::view::{CustomLineupView, WatchNowView};
use super::{
    CustomLineup, LineupError, LineupReference, LineupRejection, LineupRejectionCode, WatchNow,
    delete_lineup, read_custom_lineup_eligible, read_custom_lineup_identity,
};
use crate::features::PrimaryNav;
use crate::features::watchlists::Watchlists;
use crate::http::{
    ResponseFormat, htmx_trigger_no_content, is_htmx_request, see_other, with_api_vary,
};
use askama::Template;
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;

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

#[derive(Template)]
#[template(path = "lineup-delete-form.html")]
struct LineupDeleteFormFragment<'a> {
    form: &'a LineupDeleteView,
}

pub(crate) async fn watch_now_page(
    State(lists): State<Watchlists>,
    Query(query): Query<WatchNowQuery>,
    headers: HeaderMap,
) -> Result<Response, WebFailure> {
    let selected = query.lineup.or_else(|| {
        (headers.get("hx-trigger").and_then(|v| v.to_str().ok()) == Some("watch-now-refresh"))
            .then(|| current_url_lineup(&headers))
            .flatten()
    });
    let watch_now = WatchNow::load(&lists, selected.as_deref())
        .await
        .map_err(|error| {
            WebFailure::internal("Watch Now failed", error, "Unable to load Watch Now.")
        })?;
    let view = WatchNowView::new(&watch_now);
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
    let id = parse_positive_id(&raw_id).ok_or_else(WebFailure::not_found)?;
    let custom = read_custom_lineup_eligible(&lists, id)
        .await
        .map_err(|error| {
            WebFailure::internal(
                "Lineup read failed",
                error,
                "Unable to load lineup. Please try again.",
            )
        })?
        .ok_or_else(WebFailure::not_found)?;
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

pub(crate) async fn delete_lineup_form(
    State(lists): State<Watchlists>,
    Path(raw_id): Path<String>,
) -> Result<Html<String>, WebFailure> {
    let id = parse_positive_id(&raw_id).ok_or_else(WebFailure::not_found)?;
    let identity = read_custom_lineup_identity(&lists, id)
        .await
        .map_err(|error| {
            WebFailure::internal(
                "Delete lineup form read failed",
                error,
                "Unable to load lineup.",
            )
        })?
        .ok_or_else(WebFailure::not_found)?;
    let form = LineupDeleteView {
        lineup_id: identity.id,
        name: identity.name,
        action: format!("/rotations/custom/{}/delete", identity.id),
        error: None,
    };
    render_html(
        &LineupDeleteFormFragment { form: &form },
        "Delete lineup form render failed",
        "Unable to load delete confirmation.",
    )
}

pub(crate) async fn delete_lineup_submit(
    State(lists): State<Watchlists>,
    Path(raw_id): Path<String>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let client = ClientKind::detect(&headers, format);
    let Some(lineup_id) = parse_positive_id(&raw_id) else {
        return rejection_response(
            client,
            LineupRejection {
                code: LineupRejectionCode::NotFound,
                field: None,
                message: "Lineup not found.".into(),
            },
        );
    };
    match delete_lineup(&lists, LineupReference::Custom(lineup_id)).await {
        Ok(()) => match client {
            ClientKind::Htmx => htmx_trigger_no_content(
                &json!({ "lineup-deleted": { "id": lineup_id }, "dialog-close": "#lineup-delete-dialog" }),
            ),
            ClientKind::HtmlPage => see_other("/rotations"),
            ClientKind::JsonApi => json_response(StatusCode::OK, json!({ "success": true })),
        },
        Err(LineupError::Rejected(rejection)) if client != ClientKind::Htmx => {
            rejection_response(client, rejection)
        }
        Err(LineupError::Database(error)) if client != ClientKind::Htmx => {
            eprintln!("Delete lineup failed for {lineup_id}: {error}");
            failure_response(
                client,
                StatusCode::INTERNAL_SERVER_ERROR,
                GENERIC_SAVE_ERROR,
            )
        }
        Err(error) => {
            let message = match error {
                LineupError::Rejected(rejection) => rejection.message,
                LineupError::Database(error) => {
                    eprintln!("Delete lineup failed for {lineup_id}: {error}");
                    GENERIC_SAVE_ERROR.into()
                }
            };
            let name = read_custom_lineup_identity(&lists, lineup_id)
                .await
                .ok()
                .flatten()
                .map_or_else(|| "this lineup".to_owned(), |identity| identity.name);
            let form = LineupDeleteView {
                lineup_id,
                name,
                action: format!("/rotations/custom/{lineup_id}/delete"),
                error: Some(message),
            };
            render_htmx_fragment(
                &LineupDeleteFormFragment { form: &form },
                StatusCode::OK,
                "Lineup delete render failed",
            )
        }
    }
}

pub(crate) fn render_watch_now_fragment(watch_now: &WatchNow) -> Result<String, askama::Error> {
    WatchNowFragment {
        view: &WatchNowView::new(watch_now),
    }
    .render()
}

pub(crate) fn render_custom_lineup_fragment(
    lineup: &CustomLineup,
) -> Result<String, askama::Error> {
    CustomLineupFragment {
        view: &CustomLineupView::from_lineup(lineup),
    }
    .render()
}

pub(crate) fn current_url_lineup(headers: &HeaderMap) -> Option<String> {
    let query = headers
        .get("hx-current-url")?
        .to_str()
        .ok()?
        .split_once('?')?
        .1
        .split('#')
        .next()?;
    form_urlencoded::parse(query.as_bytes())
        .find(|(name, _)| name == "lineup")
        .map(|(_, v)| v.into_owned())
}
