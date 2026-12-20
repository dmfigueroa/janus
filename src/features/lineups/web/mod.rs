mod editor;
mod manage;

pub(crate) use editor::{
    create_lineup_submit, edit_lineup_form, edit_lineup_submit, editor_watchlists, new_lineup_form,
};
pub(crate) use manage::{
    enable_lineup_submit, manage_lineups_page, move_lineup_submit, reorder_lineups_submit,
};

use super::manage_view::LineupDeleteView;
use super::view::{CustomLineupView, WatchNowView};
use super::{
    CustomLineup, LineupError, LineupReference, LineupRejection, LineupRejectionCode, WatchNow,
    delete_lineup, read_custom_lineup_eligible, read_custom_lineup_identity,
};
use crate::features::{PrimaryNav, watchlists::Watchlists};
use crate::http::{
    ResponseFormat, WebClient, htmx_error_response, htmx_trigger_no_content, is_htmx_request,
    json_response, parse_positive_id, see_other, tpl, with_api_vary,
};
use askama::Template;
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;

pub(super) const GENERIC_SAVE_ERROR: &str = "Could not save lineup changes. Please try again.";

pub(crate) struct WebFailure(StatusCode, &'static str);
impl WebFailure {
    pub(super) const fn not_found() -> Self {
        Self(StatusCode::NOT_FOUND, "Lineup not found")
    }
    pub(super) fn internal(
        context: &str,
        error: impl std::fmt::Display,
        message: &'static str,
    ) -> Self {
        eprintln!("{context}: {error}");
        Self(StatusCode::INTERNAL_SERVER_ERROR, message)
    }
}
impl IntoResponse for WebFailure {
    fn into_response(self) -> Response {
        (self.0, self.1).into_response()
    }
}

pub(super) fn render_html<T: Template>(
    template: &T,
    context: &str,
    msg: &'static str,
) -> Result<Html<String>, WebFailure> {
    template
        .render()
        .map(Html)
        .map_err(|e| WebFailure::internal(context, e, msg))
}

pub(super) fn render_htmx_fragment<T: Template>(
    template: &T,
    status: StatusCode,
    context: &str,
) -> Response {
    match template.render() {
        Ok(html) => with_api_vary((status, Html(html)).into_response()),
        Err(error) => {
            eprintln!("{context}: {error}");
            htmx_error_response(StatusCode::INTERNAL_SERVER_ERROR, GENERIC_SAVE_ERROR)
        }
    }
}

pub(super) fn rejection_status(code: LineupRejectionCode) -> StatusCode {
    match code {
        LineupRejectionCode::ValidationError => StatusCode::BAD_REQUEST,
        LineupRejectionCode::NotFound => StatusCode::NOT_FOUND,
        LineupRejectionCode::Forbidden => StatusCode::FORBIDDEN,
    }
}

pub(super) fn rejection_json_response(rejection: &LineupRejection) -> Response {
    let mut body = json!({"success": false, "code": rejection.code, "message": rejection.message});
    if let Some(field) = rejection.field {
        body["field"] = json!(field);
    }
    json_response(rejection_status(rejection.code), body)
}

pub(super) fn rejection_response(client: WebClient, rejection: LineupRejection) -> Response {
    let status = rejection_status(rejection.code);
    if client.htmx {
        htmx_error_response(status, &rejection.message)
    } else if client.is_json() {
        rejection_json_response(&rejection)
    } else {
        with_api_vary((status, rejection.message).into_response())
    }
}

pub(super) fn failure_response(client: WebClient, status: StatusCode, message: &str) -> Response {
    if client.htmx {
        htmx_error_response(status, message)
    } else if client.is_json() {
        let code = if status == StatusCode::BAD_REQUEST {
            "validation_error"
        } else {
            "internal_error"
        };
        json_response(
            status,
            json!({"success": false, "code": code, "message": message}),
        )
    } else {
        with_api_vary((status, message.to_owned()).into_response())
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WatchNowQuery {
    lineup: Option<String>,
}

tpl!(WatchNowPage<'a>, "watch-now.html", view: &'a WatchNowView, nav: PrimaryNav);
tpl!(WatchNowFragment<'a>, "watch-now-list.html", view: &'a WatchNowView);
tpl!(CustomLineupPage<'a>, "lineup-detail.html", view: &'a CustomLineupView, nav: PrimaryNav);
tpl!(CustomLineupShell<'a>, "lineup-detail-shell.html", view: &'a CustomLineupView);
tpl!(CustomLineupFragment<'a>, "lineup-detail-list.html", view: &'a CustomLineupView);
tpl!(LineupDeleteFormFragment<'a>, "lineup-delete-form.html", form: &'a LineupDeleteView);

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
        .map_err(|e| WebFailure::internal("Watch Now failed", e, "Unable to load Watch Now."))?;
    let view = WatchNowView::new(&watch_now);
    let html = if is_htmx_request(&headers) {
        render_html(
            &WatchNowFragment { view: &view },
            "Watch Now fragment",
            "Unable to load Watch Now.",
        )?
    } else {
        render_html(
            &WatchNowPage {
                view: &view,
                nav: PrimaryNav::watch(),
            },
            "Watch Now",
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
    let msg = "Unable to load lineup. Please try again.";
    let id = parse_positive_id(&raw_id).ok_or_else(WebFailure::not_found)?;
    let custom = read_custom_lineup_eligible(&lists, id)
        .await
        .map_err(|e| WebFailure::internal("Lineup read", e, msg))?
        .ok_or_else(WebFailure::not_found)?;
    let view = CustomLineupView::from_lineup(&custom);
    let html = if is_htmx_request(&headers) {
        render_html(&CustomLineupShell { view: &view }, "Lineup shell", msg)?
    } else {
        render_html(
            &CustomLineupPage {
                view: &view,
                nav: PrimaryNav::none(),
            },
            "Lineup page",
            msg,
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
        .map_err(|e| {
            WebFailure::internal(
                "Delete lineup form read failed",
                e,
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
    let client = WebClient::from(&headers, format);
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
        Ok(()) if client.htmx => htmx_trigger_no_content(
            &json!({"lineup-deleted": {"id": lineup_id}, "dialog-close": "#lineup-delete-dialog"}),
        ),
        Ok(()) if client.is_json() => json_response(StatusCode::OK, json!({"success": true})),
        Ok(()) => see_other("/rotations"),
        Err(LineupError::Rejected(r)) if !client.htmx => rejection_response(client, r),
        Err(LineupError::Database(e)) if !client.htmx => {
            eprintln!("Delete lineup failed for {lineup_id}: {e}");
            failure_response(
                client,
                StatusCode::INTERNAL_SERVER_ERROR,
                GENERIC_SAVE_ERROR,
            )
        }
        Err(error) => {
            let message = match error {
                LineupError::Rejected(r) => r.message,
                LineupError::Database(e) => {
                    eprintln!("Delete lineup failed for {lineup_id}: {e}");
                    GENERIC_SAVE_ERROR.into()
                }
            };
            let name = read_custom_lineup_identity(&lists, lineup_id)
                .await
                .ok()
                .flatten()
                .map_or_else(|| "this lineup".to_owned(), |id| id.name);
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
        .find(|(k, _)| k == "lineup")
        .map(|(_, v)| v.into_owned())
}
