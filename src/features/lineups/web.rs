pub(crate) use super::editor::{
    create_lineup_submit, edit_lineup_form, edit_lineup_submit, editor_watchlists, new_lineup_form,
};
use super::rules::parse_json_reference;
use super::view::{CustomLineupView, LineupDeleteView, ManageLineupsView, WatchNowView};
use super::*;
use crate::features::PrimaryNav;
use crate::features::watchlists::{Watchlists, mcp::lineups::list_envelope};
use crate::features::wrapped::{current_seasonal_review_year, local_timezone_offset};
use crate::http::*;
use askama::Template;
use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::*,
};
use serde::Deserialize;
use serde_json::json;

pub(super) const GENERIC_SAVE_ERROR: &str = "Could not save lineup changes. Please try again.";

pub(crate) struct WebFailure(StatusCode, &'static str);

impl WebFailure {
    pub(super) const fn not_found() -> Self {
        Self(StatusCode::NOT_FOUND, "Lineup not found")
    }

    pub(super) fn internal(context: &str, error: impl std::fmt::Display, message: &'static str) -> Self {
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
    template.render().map(Html).map_err(|error| WebFailure::internal(context, error, msg))
}

pub(super) fn render_htmx_fragment<T: Template>(template: &T, status: StatusCode, context: &str) -> Response {
    template.render().map_or_else(
        |error| {
            eprintln!("{context}: {error}");
            htmx_error_response(StatusCode::INTERNAL_SERVER_ERROR, GENERIC_SAVE_ERROR)
        },
        |html| with_api_vary((status, Html(html)).into_response()),
    )
}

fn rejection_status(code: LineupRejectionCode) -> StatusCode {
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

fn respond_error(client: WebClient, status: StatusCode, code: &str, message: &str) -> Response {
    if client.htmx {
        htmx_error_response(status, message)
    } else if client.is_json() {
        json_error(status, code, message)
    } else {
        with_api_vary((status, message.to_owned()).into_response())
    }
}

fn rejection_response(client: WebClient, rejection: LineupRejection) -> Response {
    if client.is_json() {
        rejection_json_response(&rejection)
    } else {
        respond_error(client, rejection_status(rejection.code), "", &rejection.message)
    }
}

pub(super) fn failure_response(client: WebClient, status: StatusCode, message: &str) -> Response {
    respond_error(
        client,
        status,
        if status == StatusCode::BAD_REQUEST { "validation_error" } else { "internal_error" },
        message,
    )
}

pub(super) fn not_found_rejection(client: WebClient) -> Response {
    rejection_response(
        client,
        LineupRejection { code: LineupRejectionCode::NotFound, field: None, message: "Lineup not found.".into() },
    )
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WatchNowQuery {
    lineup: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct CustomLineupQuery {
    offset: Option<usize>,
    append: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct MoveLineupFields {
    reference: String,
    direction: LineupMoveDirection,
}

tpl!(WatchNowPage<'a>, "watch-now.html", view: &'a WatchNowView, nav: PrimaryNav, janus_end_year: Option<i32>, focus_heading: bool);

tpl!(WatchNowFragment<'a>, "watch-now-list.html", view: &'a WatchNowView, focus_heading: bool);

tpl!(CustomLineupPage<'a>, "lineup-detail.html", view: &'a CustomLineupView, nav: PrimaryNav);

tpl!(CustomLineupShell<'a>, "lineup-detail-shell.html", view: &'a CustomLineupView);

tpl!(CustomLineupFragment<'a>, "lineup-detail-list.html", view: &'a CustomLineupView);

tpl!(CustomLineupChunk<'a>, "lineup-detail-chunk.html", view: &'a CustomLineupView);

tpl!(LineupDeleteFormFragment<'a>, "lineup-delete-form.html", form: &'a LineupDeleteView);

tpl!(ManageLineupsPage<'a>, "rotations.html", view: &'a ManageLineupsView, nav: PrimaryNav);

tpl!(ManageLineupsFragment<'a>, "rotations-list.html", view: &'a ManageLineupsView);

tpl!(ReorderLineupsFragment<'a>, "rotations-reorder-response.html", view: &'a ManageLineupsView, status_message: Option<String>, reorder_error: Option<&'a str>);

pub(crate) async fn watch_now_page(
    State(lists): State<Watchlists>,

    Query(query): Query<WatchNowQuery>,

    format: ResponseFormat,

    headers: HeaderMap,
) -> Result<Response, WebFailure> {
    let is_refresh = headers.get("hx-trigger").and_then(|value| value.to_str().ok()) == Some("watch-now-refresh");
    let selected = query.lineup.or_else(|| is_refresh.then(|| current_url_lineup(&headers)).flatten());
    let watch_now = WatchNow::load(&lists, selected.as_deref())
        .await
        .map_err(|error| WebFailure::internal("Watch Now failed", error, "Unable to load Watch Now."))?;
    let view = WatchNowView::new(&watch_now);
    let html = if format.representation() == Representation::Html {
        render_html(
            &WatchNowFragment { view: &view, focus_heading: !is_refresh },
            "Watch Now fragment",
            "Unable to load Watch Now.",
        )?
    } else {
        let janus_end_year = current_seasonal_review_year(local_timezone_offset());
        render_html(
            &WatchNowPage { view: &view, nav: PrimaryNav::watch(), janus_end_year, focus_heading: false },
            "Watch Now",
            "Unable to load Watch Now.",
        )?
    };
    Ok(vary_response(format, html.into_response()))
}

pub(crate) async fn custom_lineup_page(
    State(lists): State<Watchlists>,

    Path(raw_id): Path<String>,

    Query(query): Query<CustomLineupQuery>,

    format: ResponseFormat,
) -> Result<Response, WebFailure> {
    let msg = "Unable to load lineup. Please try again.";
    let id = parse_positive_id(&raw_id).ok_or_else(WebFailure::not_found)?;
    let offset = query.offset.unwrap_or(0);
    let append = query.append.as_deref() == Some("1");
    let (custom, has_more) = read_custom_lineup_eligible_page(&lists, id, offset, CUSTOM_LINEUP_PAGE_SIZE)
        .await
        .map_err(|error| WebFailure::internal("Lineup read", error, msg))?
        .ok_or_else(WebFailure::not_found)?;
    let next_offset = has_more.then_some(offset + custom.eligible_watchlists.len());
    let is_fragment = format.representation() == Representation::Html;
    let html = if is_fragment && append {
        let view = CustomLineupView::from_lineup_chunk(&custom, next_offset);
        render_html(&CustomLineupChunk { view: &view }, "Lineup chunk", msg)?
    } else if is_fragment {
        let view = CustomLineupView::from_lineup(&custom, next_offset);
        render_html(&CustomLineupShell { view: &view }, "Lineup shell", msg)?
    } else {
        let view = CustomLineupView::from_lineup(&custom, next_offset);
        render_html(&CustomLineupPage { view: &view, nav: PrimaryNav::none() }, "Lineup page", msg)?
    };
    Ok(vary_response(format, html.into_response()))
}

pub(crate) async fn delete_lineup_form(
    State(lists): State<Watchlists>,

    Path(raw_id): Path<String>,
) -> Result<Html<String>, WebFailure> {
    let id = parse_positive_id(&raw_id).ok_or_else(WebFailure::not_found)?;
    let identity = read_custom_lineup_identity(&lists, id)
        .await
        .map_err(|error| WebFailure::internal("Delete lineup form read failed", error, "Unable to load lineup."))?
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
        return not_found_rejection(client);
    };
    match delete_lineup(&lists, LineupReference::Custom(lineup_id)).await {
        Ok(()) if client.htmx => htmx_trigger_no_content(
            &json!({"lineup-deleted": {"id": lineup_id}, "dialog-close": "#lineup-delete-dialog"}),
        ),
        Ok(()) if client.is_json() => json_response(StatusCode::OK, json!({"success": true})),
        Ok(()) => see_other("/rotations"),
        Err(LineupError::Rejected(rejection)) if !client.htmx => rejection_response(client, rejection),
        Err(LineupError::Database(error)) if !client.htmx => {
            eprintln!("Delete lineup failed for {lineup_id}: {error}");
            failure_response(client, StatusCode::INTERNAL_SERVER_ERROR, GENERIC_SAVE_ERROR)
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

pub(crate) async fn manage_lineups_page(
    State(lists): State<Watchlists>,

    format: ResponseFormat,

    headers: HeaderMap,
) -> Response {
    let client = WebClient::from(&headers, format);
    let fail = |ctx: &str, err: &dyn std::fmt::Display| {
        eprintln!("{ctx}: {err}");
        failure_response(client, StatusCode::INTERNAL_SERVER_ERROR, "Unable to load lineups.")
    };
    if client.is_json() {
        return match read_lineups(&lists).await {
            Ok(lineups) => json_response(StatusCode::OK, list_envelope(&lineups)),
            Err(error) => fail("Manage Lineups failed", &error),
        };
    }
    let lineups = match read_lineup_overviews(&lists).await {
        Ok(lineups) => lineups,
        Err(error) => return fail("Manage Lineups failed", &error),
    };
    let view = ManageLineupsView::from_lineups(&lineups);
    let rendered = if format.representation() == Representation::Html {
        ManageLineupsFragment { view: &view }.render()
    } else {
        ManageLineupsPage { view: &view, nav: PrimaryNav::none() }.render()
    };
    rendered.map_or_else(
        |error| fail("Manage Lineups render failed", &error),
        |html| vary_response(format, Html(html).into_response()),
    )
}

pub(crate) async fn enable_lineup_submit(
    State(lists): State<Watchlists>,

    format: ResponseFormat,

    headers: HeaderMap,

    body: Bytes,
) -> Response {
    let client = WebClient::from(&headers, format);
    let (reference, enabled) = match parse_enable(&headers, &body) {
        Ok(parsed) => parsed,
        Err(message) => return failure_response(client, StatusCode::BAD_REQUEST, message),
    };
    let token = reference.to_string();
    let outcome = update_lineup(&lists, reference, LineupChanges { name: None, enabled: Some(enabled) }).await;
    if !client.htmx {
        return non_htmx_outcome(client, "Enable lineup failed", outcome);
    }
    htmx_overviews(&lists, "Enable lineup failed", outcome, |view, msg| {
        if let Some(row) = msg.and_then(|_| view.rows.iter_mut().find(|row| row.reference_token == token)) {
            row.row_error = msg.map(str::to_owned);
        }
        render_htmx_fragment(&ManageLineupsFragment { view }, StatusCode::OK, "Manage Lineups")
    })
    .await
}

pub(crate) async fn reorder_lineups_submit(
    State(lists): State<Watchlists>,

    format: ResponseFormat,

    headers: HeaderMap,

    body: Bytes,
) -> Response {
    let client = WebClient::from(&headers, format);
    match parse_reorder(&headers, &body) {
        Ok((refs, moved)) => {
            reorder_response(&lists, client, moved.as_deref(), reorder_lineups(&lists, &refs).await).await
        }
        Err(message) => failure_response(client, StatusCode::BAD_REQUEST, message),
    }
}

pub(crate) async fn move_lineup_submit(
    State(lists): State<Watchlists>,

    format: ResponseFormat,

    headers: HeaderMap,

    FormOrJson(fields): FormOrJson<MoveLineupFields>,
) -> Response {
    let client = WebClient::from(&headers, format);
    match fields.reference.parse() {
        Ok(reference) => {
            reorder_response(
                &lists,
                client,
                Some(&fields.reference),
                move_lineup(&lists, reference, fields.direction).await,
            )
            .await
        }
        Err(message) => failure_response(client, StatusCode::BAD_REQUEST, message),
    }
}

async fn reorder_response(
    lists: &Watchlists,

    client: WebClient,

    moved: Option<&str>,

    outcome: Result<(), LineupError>,
) -> Response {
    if !client.htmx {
        return non_htmx_outcome(client, "Reorder lineups failed", outcome);
    }
    htmx_overviews(lists, "Reorder lineups failed", outcome, |view, err| {
        let status_message = err.is_none().then(|| view.moved_status(moved)).flatten();
        let mut response = render_htmx_fragment(
            &ReorderLineupsFragment { view, status_message, reorder_error: err },
            StatusCode::OK,
            "Manage Lineups reorder",
        );
        if let Some(msg) = err {
            set_header(&mut response, "x-janus-message", msg);
        }
        response
    })
    .await
}

async fn htmx_overviews(
    lists: &Watchlists,

    context: &str,

    outcome: Result<(), LineupError>,

    render: impl FnOnce(&mut ManageLineupsView, Option<&str>) -> Response,
) -> Response {
    let (status, error_msg) = match &outcome {
        Ok(()) => (StatusCode::OK, None),
        Err(LineupError::Rejected(rejection)) => (rejection_status(rejection.code), Some(rejection.message.as_str())),
        Err(LineupError::Database(error)) => {
            eprintln!("{context}: {error}");
            (StatusCode::INTERNAL_SERVER_ERROR, Some(GENERIC_SAVE_ERROR))
        }
    };
    let Ok(lineups) = read_lineup_overviews(lists).await else {
        return htmx_error_response(StatusCode::INTERNAL_SERVER_ERROR, error_msg.unwrap_or(GENERIC_SAVE_ERROR));
    };
    let mut view = ManageLineupsView::from_lineups(&lineups);
    let mut response = render(&mut view, error_msg);
    if response.status() == StatusCode::OK {
        *response.status_mut() = status;
    }
    response
}

fn non_htmx_outcome(client: WebClient, context: &str, outcome: Result<(), LineupError>) -> Response {
    match outcome {
        Ok(()) if client.is_json() => json_response(StatusCode::OK, json!({"success": true})),
        Ok(()) => see_other("/rotations"),
        Err(LineupError::Rejected(rejection)) => rejection_response(client, rejection),
        Err(LineupError::Database(error)) => {
            eprintln!("{context}: {error}");
            failure_response(client, StatusCode::INTERNAL_SERVER_ERROR, GENERIC_SAVE_ERROR)
        }
    }
}

fn parse_json_object(body: &Bytes) -> Result<serde_json::Map<String, serde_json::Value>, &'static str> {
    serde_json::from_slice(body).map_err(|_| "Invalid JSON payload.")
}

fn parse_enable(headers: &HeaderMap, body: &Bytes) -> Result<(LineupReference, bool), &'static str> {
    if is_json_content_type(headers) {
        let map = parse_json_object(body)?;
        let enabled = map.get("enabled").and_then(|value| value.as_bool()).ok_or("Invalid JSON payload.")?;
        return Ok((parse_json_reference(map.get("reference").ok_or("Invalid JSON payload.")?)?, enabled));
    }
    let (mut reference, mut enabled) = (None, None);
    for (key, value) in form_urlencoded::parse(body) {
        if key == "reference" {
            reference = value.parse().ok();
        } else if key == "enabled" {
            enabled = parse_form_bool(&value);
        }
    }
    Ok((reference.ok_or("Invalid lineup reference.")?, enabled.ok_or("Invalid enabled state.")?))
}

fn parse_reorder(headers: &HeaderMap, body: &Bytes) -> Result<(Vec<LineupReference>, Option<String>), &'static str> {
    if is_json_content_type(headers) {
        let map = parse_json_object(body)?;
        let items = map
            .get("references")
            .or_else(|| map.get("lineups"))
            .and_then(|value| value.as_array())
            .ok_or("Invalid JSON payload.")?;
        return Ok((items.iter().map(parse_json_reference).collect::<Result<_, _>>()?, None));
    }
    let (mut refs, mut moved) = (Vec::new(), None);
    for (key, value) in form_urlencoded::parse(body) {
        match key.as_ref() {
            "reference" => refs.push(value.parse()?),
            "references" => {
                for token in value.split(',').filter(|part| !part.trim().is_empty()) {
                    refs.push(token.parse()?);
                }
            }
            "moved" if !value.trim().is_empty() => moved = Some(value.into_owned()),
            _ => {}
        }
    }
    Ok((refs, moved))
}

pub(crate) fn render_watch_now_fragment(watch_now: &WatchNow) -> Result<String, askama::Error> {
    WatchNowFragment { view: &WatchNowView::new(watch_now), focus_heading: false }.render()
}

pub(crate) fn render_custom_lineup_fragment(
    lineup: &CustomLineup,
    next_offset: Option<usize>,
) -> Result<String, askama::Error> {
    CustomLineupFragment { view: &CustomLineupView::from_lineup(lineup, next_offset) }.render()
}

pub(crate) fn current_url_lineup(headers: &HeaderMap) -> Option<String> {
    let query = headers.get("hx-current-url")?.to_str().ok()?.split_once('?')?.1.split('#').next()?;
    form_urlencoded::parse(query.as_bytes()).find(|(key, _)| key == "lineup").map(|(_, value)| value.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watch_now_page_shows_janus_end_only_when_seasonal_year_present() {
        let view = WatchNowView::Empty;
        let visible =
            WatchNowPage { view: &view, nav: PrimaryNav::watch(), janus_end_year: Some(2026), focus_heading: false }
                .render()
                .expect("render visible Watch Now");
        assert!(
            visible.contains("janus-end-banner")
                && visible.contains(r#"href="/wrapped/2026""#)
                && visible.contains("Janus End")
        );
        assert!(!visible.contains("Wrapped"));

        let hidden = WatchNowPage { view: &view, nav: PrimaryNav::watch(), janus_end_year: None, focus_heading: false }
            .render()
            .expect("render hidden Watch Now");
        assert!(!hidden.contains("janus-end-banner") && !hidden.contains("Janus End") && !hidden.contains("/wrapped"));
    }
}
