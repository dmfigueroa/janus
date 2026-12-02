use super::manage_view::{
    LineupDeleteView, LineupEditorDraft, LineupEditorSurface, LineupEditorView, ManageLineupsView,
    parse_reference_token,
};
use super::view::{CustomLineupView, WatchNowView};
use super::{
    CustomLineup, Lineup, LineupChanges, LineupErrorField, LineupReference, LineupRejection,
    LineupRejectionCode, SaveCustomLineup, SystemLineupKey, delete_lineup, read_lineup,
    read_lineup_management, read_lineups, reorder_lineups, save_custom_lineup, update_lineup,
};
use crate::features::PrimaryNav;
use crate::features::watchlists::Watchlists;
use crate::features::watchlists::mcp::lineups::list_envelope;
use crate::http::{
    Representation, ResponseFormat, is_htmx_request, see_other, see_other_owned, with_api_vary,
};
use askama::Template;
use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

type Failure = (StatusCode, &'static str);

const GENERIC_SAVE_ERROR: &str = "Could not save lineup changes. Please try again.";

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
#[template(path = "rotations.html")]
struct ManageLineupsPage<'a> {
    view: &'a ManageLineupsView,
    nav: PrimaryNav,
}

#[derive(Template)]
#[template(path = "rotations-list.html")]
struct ManageLineupsFragment<'a> {
    view: &'a ManageLineupsView,
}

#[derive(Template)]
#[template(path = "lineup-editor-form.html")]
struct LineupEditorFormFragment<'a> {
    form: &'a LineupEditorView,
}

#[derive(Template)]
#[template(path = "lineup-delete-form.html")]
struct LineupDeleteFormFragment<'a> {
    form: &'a LineupDeleteView,
}

#[derive(Deserialize, Default)]
pub(crate) struct SurfaceQuery {
    surface: Option<String>,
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

pub(crate) async fn manage_lineups_page(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let htmx = is_htmx_request(&headers);
    let lineups = match read_lineups(&lists).await {
        Ok(lineups) => lineups,
        Err(error) => {
            eprintln!("Manage Lineups failed: {error}");
            return failure_response(
                htmx,
                format,
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to load lineups.",
            );
        }
    };
    if !htmx && format.representation() == Representation::Json {
        return json_response(StatusCode::OK, list_envelope(&lineups));
    }
    let view = ManageLineupsView::from_lineups(&lineups);
    let rendered = if htmx {
        ManageLineupsFragment { view: &view }.render()
    } else {
        ManageLineupsPage {
            view: &view,
            nav: PrimaryNav::none(),
        }
        .render()
    };
    match rendered {
        Ok(html) => with_api_vary(Html(html).into_response()),
        Err(error) => {
            eprintln!("Manage Lineups render failed: {error}");
            failure_response(
                htmx,
                format,
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to load lineups.",
            )
        }
    }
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

pub(crate) async fn new_lineup_form(
    State(lists): State<Watchlists>,
) -> Result<Html<String>, Failure> {
    let data = read_lineup_management(&lists).await.map_err(|error| {
        eprintln!("New lineup form read failed: {error}");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Unable to load watchlists.",
        )
    })?;
    let form = LineupEditorView::create(&data.watchlists);
    LineupEditorFormFragment { form: &form }
        .render()
        .map(Html)
        .map_err(|error| {
            eprintln!("New lineup form render failed: {error}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to load lineup form.",
            )
        })
}

pub(crate) async fn edit_lineup_form(
    State(lists): State<Watchlists>,
    Path(raw_id): Path<String>,
    Query(query): Query<SurfaceQuery>,
) -> Result<Html<String>, Failure> {
    let lineup_id =
        parse_positive_id(&raw_id).ok_or((StatusCode::NOT_FOUND, "Lineup not found"))?;
    let data = read_lineup_management(&lists).await.map_err(|error| {
        eprintln!("Edit lineup form read failed for {lineup_id}: {error}");
        (StatusCode::INTERNAL_SERVER_ERROR, "Unable to load lineup.")
    })?;
    let Some(Lineup::Custom(custom)) = data
        .lineups
        .iter()
        .find(|entry| entry.reference() == LineupReference::Custom(lineup_id))
    else {
        return Err((StatusCode::NOT_FOUND, "Lineup not found"));
    };
    let form = LineupEditorView::edit(
        custom,
        &data.watchlists,
        LineupEditorSurface::parse(query.surface.as_deref()),
    );
    LineupEditorFormFragment { form: &form }
        .render()
        .map(Html)
        .map_err(|error| {
            eprintln!("Edit lineup form render failed for {lineup_id}: {error}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to load lineup form.",
            )
        })
}

pub(crate) async fn create_lineup_submit(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    save_lineup_submit(lists, None, format, headers, body).await
}

pub(crate) async fn edit_lineup_submit(
    State(lists): State<Watchlists>,
    Path(raw_id): Path<String>,
    format: ResponseFormat,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let htmx = is_htmx_request(&headers);
    let Some(lineup_id) = parse_positive_id(&raw_id) else {
        return rejection_json_or_text(
            htmx,
            format,
            LineupRejection {
                code: LineupRejectionCode::NotFound,
                field: None,
                message: "Lineup not found.".into(),
            },
        );
    };
    save_lineup_submit(lists, Some(lineup_id), format, headers, body).await
}

async fn save_lineup_submit(
    lists: Watchlists,
    lineup_id: Option<i64>,
    format: ResponseFormat,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let htmx = is_htmx_request(&headers);
    let draft = match parse_editor_payload(&headers, &body) {
        Ok(draft) => draft,
        Err(message) => {
            return failure_response(htmx, format, StatusCode::BAD_REQUEST, &message);
        }
    };
    let surface = draft.surface;
    let outcome = save_custom_lineup(
        &lists,
        SaveCustomLineup {
            id: lineup_id,
            name: draft.name.clone(),
            watchlist_ids: draft.selected_ids.clone(),
        },
    )
    .await;

    match outcome {
        Ok(Ok(saved_id)) => {
            if htmx {
                let action = if lineup_id.is_some() {
                    "edit"
                } else {
                    "create"
                };
                let trigger = json!({
                    "lineup-saved": {
                        "surface": surface.as_str(),
                        "id": saved_id,
                        "action": action,
                    }
                });
                trigger_no_content(trigger)
            } else if format.representation() == Representation::Html {
                let target = if surface == LineupEditorSurface::Detail {
                    format!("/v2/rotations/custom/{saved_id}")
                } else {
                    "/v2/rotations".to_owned()
                };
                see_other_owned(target)
            } else {
                json_response(StatusCode::OK, json!({ "success": true, "id": saved_id }))
            }
        }
        Ok(Err(rejection)) => {
            if htmx || format.representation() == Representation::Html {
                let watchlists = read_lineup_management(&lists)
                    .await
                    .map(|data| data.watchlists)
                    .unwrap_or_default();
                let (name_error, general_error) = match rejection.field {
                    Some(LineupErrorField::Name) => (Some(rejection.message), None),
                    None => (None, Some(rejection.message)),
                };
                let form = LineupEditorView::from_draft(
                    lineup_id,
                    draft,
                    &watchlists,
                    name_error,
                    general_error,
                );
                render_editor_form(&form, StatusCode::OK)
            } else {
                rejection_json_response(&rejection)
            }
        }
        Err(error) => {
            eprintln!("Save lineup failed: {error}");
            if htmx || format.representation() == Representation::Html {
                let watchlists = read_lineup_management(&lists)
                    .await
                    .map(|data| data.watchlists)
                    .unwrap_or_default();
                let form = LineupEditorView::from_draft(
                    lineup_id,
                    draft,
                    &watchlists,
                    None,
                    Some(GENERIC_SAVE_ERROR.into()),
                );
                render_editor_form(&form, StatusCode::OK)
            } else {
                json_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    json!({
                        "success": false,
                        "code": "internal_error",
                        "message": GENERIC_SAVE_ERROR,
                    }),
                )
            }
        }
    }
}

pub(crate) async fn enable_lineup_submit(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let htmx = is_htmx_request(&headers);
    let (reference, enabled) = match parse_enable_payload(&headers, &body) {
        Ok(parsed) => parsed,
        Err(message) => {
            return failure_response(htmx, format, StatusCode::BAD_REQUEST, &message);
        }
    };
    match update_lineup(
        &lists,
        reference,
        LineupChanges {
            name: None,
            enabled: Some(enabled),
        },
    )
    .await
    {
        Ok(Ok(())) => {
            if htmx {
                render_manage_list_response(&lists).await
            } else if format.representation() == Representation::Html {
                see_other("/v2/rotations")
            } else {
                json_response(StatusCode::OK, json!({ "success": true }))
            }
        }
        Ok(Err(rejection)) => rejection_json_or_text(htmx, format, rejection),
        Err(error) => {
            eprintln!("Enable lineup failed: {error}");
            failure_response(
                htmx,
                format,
                StatusCode::INTERNAL_SERVER_ERROR,
                GENERIC_SAVE_ERROR,
            )
        }
    }
}

pub(crate) async fn delete_lineup_form(
    State(lists): State<Watchlists>,
    Path(raw_id): Path<String>,
) -> Result<Html<String>, Failure> {
    let lineup_id =
        parse_positive_id(&raw_id).ok_or((StatusCode::NOT_FOUND, "Lineup not found"))?;
    let lineup = read_lineup(&lists, LineupReference::Custom(lineup_id))
        .await
        .map_err(|error| {
            eprintln!("Delete lineup form read failed for {lineup_id}: {error}");
            (StatusCode::INTERNAL_SERVER_ERROR, "Unable to load lineup.")
        })?;
    let Some(Lineup::Custom(custom)) = lineup else {
        return Err((StatusCode::NOT_FOUND, "Lineup not found"));
    };
    let form = LineupDeleteView::for_lineup(&custom, None);
    LineupDeleteFormFragment { form: &form }
        .render()
        .map(Html)
        .map_err(|error| {
            eprintln!("Delete lineup form render failed for {lineup_id}: {error}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to load delete confirmation.",
            )
        })
}

pub(crate) async fn delete_lineup_submit(
    State(lists): State<Watchlists>,
    Path(raw_id): Path<String>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let htmx = is_htmx_request(&headers);
    let Some(lineup_id) = parse_positive_id(&raw_id) else {
        return rejection_json_or_text(
            htmx,
            format,
            LineupRejection {
                code: LineupRejectionCode::NotFound,
                field: None,
                message: "Lineup not found.".into(),
            },
        );
    };
    let existing_name = read_lineup(&lists, LineupReference::Custom(lineup_id))
        .await
        .ok()
        .flatten()
        .map(|lineup| lineup.identity().name.clone())
        .unwrap_or_else(|| "this lineup".to_owned());

    match delete_lineup(&lists, LineupReference::Custom(lineup_id)).await {
        Ok(Ok(())) => {
            if htmx {
                trigger_no_content(json!({ "lineup-deleted": { "id": lineup_id } }))
            } else if format.representation() == Representation::Html {
                see_other("/v2/rotations")
            } else {
                json_response(StatusCode::OK, json!({ "success": true }))
            }
        }
        Ok(Err(rejection)) => {
            if htmx {
                let form = LineupDeleteView {
                    lineup_id,
                    name: existing_name,
                    action: format!("/v2/rotations/custom/{lineup_id}/delete"),
                    error: Some(rejection.message),
                };
                render_delete_form(&form, StatusCode::OK)
            } else {
                rejection_json_or_text(false, format, rejection)
            }
        }
        Err(error) => {
            eprintln!("Delete lineup failed for {lineup_id}: {error}");
            if htmx {
                let form = LineupDeleteView {
                    lineup_id,
                    name: existing_name,
                    action: format!("/v2/rotations/custom/{lineup_id}/delete"),
                    error: Some(GENERIC_SAVE_ERROR.into()),
                };
                render_delete_form(&form, StatusCode::OK)
            } else {
                failure_response(
                    false,
                    format,
                    StatusCode::INTERNAL_SERVER_ERROR,
                    GENERIC_SAVE_ERROR,
                )
            }
        }
    }
}

pub(crate) async fn reorder_lineups_submit(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let htmx = is_htmx_request(&headers);
    let references = match parse_reorder_payload(&headers, &body) {
        Ok(references) => references,
        Err(message) => {
            return failure_response(htmx, format, StatusCode::BAD_REQUEST, &message);
        }
    };
    match reorder_lineups(&lists, &references).await {
        Ok(Ok(())) => {
            if htmx {
                render_manage_list_response(&lists).await
            } else if format.representation() == Representation::Html {
                see_other("/v2/rotations")
            } else {
                json_response(StatusCode::OK, json!({ "success": true }))
            }
        }
        Ok(Err(rejection)) => rejection_json_or_text(htmx, format, rejection),
        Err(error) => {
            eprintln!("Reorder lineups failed: {error}");
            failure_response(
                htmx,
                format,
                StatusCode::INTERNAL_SERVER_ERROR,
                GENERIC_SAVE_ERROR,
            )
        }
    }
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

async fn render_manage_list_response(lists: &Watchlists) -> Response {
    match read_lineups(lists).await {
        Ok(lineups) => {
            let view = ManageLineupsView::from_lineups(&lineups);
            let rendered = ManageLineupsFragment { view: &view }.render();
            match rendered {
                Ok(html) => with_api_vary(Html(html).into_response()),
                Err(error) => {
                    eprintln!("Manage Lineups fragment render failed: {error}");
                    htmx_error_response(StatusCode::INTERNAL_SERVER_ERROR, GENERIC_SAVE_ERROR)
                }
            }
        }
        Err(error) => {
            eprintln!("Manage Lineups reload failed: {error}");
            htmx_error_response(StatusCode::INTERNAL_SERVER_ERROR, GENERIC_SAVE_ERROR)
        }
    }
}

fn render_editor_form(form: &LineupEditorView, status: StatusCode) -> Response {
    let rendered = LineupEditorFormFragment { form }.render();
    match rendered {
        Ok(html) => with_api_vary((status, Html(html)).into_response()),
        Err(error) => {
            eprintln!("Lineup editor render failed: {error}");
            htmx_error_response(StatusCode::INTERNAL_SERVER_ERROR, GENERIC_SAVE_ERROR)
        }
    }
}

fn render_delete_form(form: &LineupDeleteView, status: StatusCode) -> Response {
    let rendered = LineupDeleteFormFragment { form }.render();
    match rendered {
        Ok(html) => with_api_vary((status, Html(html)).into_response()),
        Err(error) => {
            eprintln!("Lineup delete render failed: {error}");
            htmx_error_response(StatusCode::INTERNAL_SERVER_ERROR, GENERIC_SAVE_ERROR)
        }
    }
}

fn trigger_no_content(trigger: Value) -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    if let Ok(value) = HeaderValue::from_str(&trigger.to_string()) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("hx-trigger"), value);
    }
    with_api_vary(response)
}

fn json_response(status: StatusCode, body: Value) -> Response {
    with_api_vary((status, Json(body)).into_response())
}

fn rejection_status(code: LineupRejectionCode) -> StatusCode {
    match code {
        LineupRejectionCode::ValidationError => StatusCode::BAD_REQUEST,
        LineupRejectionCode::NotFound => StatusCode::NOT_FOUND,
        LineupRejectionCode::Forbidden => StatusCode::FORBIDDEN,
    }
}

fn rejection_json_response(rejection: &LineupRejection) -> Response {
    let mut body = json!({
        "success": false,
        "code": rejection.code.as_str(),
        "message": rejection.message,
    });
    if let Some(field) = rejection.field {
        body["field"] = json!(field.as_str());
    }
    json_response(rejection_status(rejection.code), body)
}

fn rejection_json_or_text(
    htmx: bool,
    format: ResponseFormat,
    rejection: LineupRejection,
) -> Response {
    let status = rejection_status(rejection.code);
    if htmx {
        return htmx_error_response(status, &rejection.message);
    }
    if format.representation() == Representation::Html {
        return with_api_vary((status, rejection.message).into_response());
    }
    rejection_json_response(&rejection)
}

fn failure_response(
    htmx: bool,
    format: ResponseFormat,
    status: StatusCode,
    message: &str,
) -> Response {
    if htmx {
        return htmx_error_response(status, message);
    }
    if format.representation() == Representation::Html {
        return with_api_vary((status, message.to_owned()).into_response());
    }
    let code = if status == StatusCode::BAD_REQUEST {
        "validation_error"
    } else {
        "internal_error"
    };
    json_response(
        status,
        json!({
            "success": false,
            "code": code,
            "message": message,
        }),
    )
}

fn htmx_error_response(status: StatusCode, message: &str) -> Response {
    let mut response = (status, message.to_owned()).into_response();
    if let Ok(value) = HeaderValue::from_str(message) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("x-janus-message"), value);
    }
    with_api_vary(response)
}

fn is_json_content_type(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(';')
                .next()
                .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/json"))
        })
}

fn parse_editor_payload(headers: &HeaderMap, body: &Bytes) -> Result<LineupEditorDraft, String> {
    if is_json_content_type(headers) {
        let value: Value =
            serde_json::from_slice(body).map_err(|_| "Invalid JSON payload.".to_owned())?;
        let object = value
            .as_object()
            .ok_or_else(|| "Expected a JSON object.".to_owned())?;
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let mut selected_ids = Vec::new();
        if let Some(raw_ids) = object.get("watchlistIds") {
            let ids = raw_ids
                .as_array()
                .ok_or_else(|| "watchlistIds must be an array.".to_owned())?;
            for raw_id in ids {
                let id = raw_id
                    .as_i64()
                    .ok_or_else(|| "watchlistIds must contain integers.".to_owned())?;
                selected_ids.push(id);
            }
        }
        let search = object
            .get("search")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let selected_only = object
            .get("selectedOnly")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let surface = LineupEditorSurface::parse(object.get("surface").and_then(Value::as_str));
        return Ok(LineupEditorDraft {
            name,
            selected_ids,
            search,
            selected_only,
            surface,
        });
    }

    let pairs = parse_form_pairs(body);
    let mut name = String::new();
    let mut selected_ids = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut search = String::new();
    let mut selected_only = false;
    let mut surface = LineupEditorSurface::Manage;
    for (key, value) in pairs {
        match key.as_str() {
            "name" => name = value,
            "watchlistIds" => {
                if value.is_empty() {
                    continue;
                }
                let id = value
                    .parse::<i64>()
                    .map_err(|_| "Invalid watchlist identifier.".to_owned())?;
                if seen_ids.insert(id) {
                    selected_ids.push(id);
                }
            }
            "search" => search = value,
            "selectedOnly" => selected_only = matches!(value.as_str(), "true" | "1" | "on"),
            "surface" => surface = LineupEditorSurface::parse(Some(value.as_str())),
            _ => {}
        }
    }
    Ok(LineupEditorDraft {
        name,
        selected_ids,
        search,
        selected_only,
        surface,
    })
}

fn parse_enable_payload(
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<(LineupReference, bool), String> {
    if is_json_content_type(headers) {
        let value: Value =
            serde_json::from_slice(body).map_err(|_| "Invalid JSON payload.".to_owned())?;
        let object = value
            .as_object()
            .ok_or_else(|| "Expected a JSON object.".to_owned())?;
        let reference = object
            .get("reference")
            .and_then(parse_json_reference)
            .ok_or_else(|| "Invalid lineup reference.".to_owned())?;
        let enabled = object
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| "enabled must be a boolean.".to_owned())?;
        return Ok((reference, enabled));
    }

    let pairs = parse_form_pairs(body);
    let mut reference = None;
    let mut enabled = None;
    for (key, value) in pairs {
        match key.as_str() {
            "reference" => reference = parse_reference_token(&value),
            "enabled" => {
                enabled = match value.as_str() {
                    "true" | "1" | "on" => Some(true),
                    "false" | "0" => Some(false),
                    _ => None,
                };
            }
            _ => {}
        }
    }
    let reference = reference.ok_or_else(|| "Invalid lineup reference.".to_owned())?;
    let enabled = enabled.ok_or_else(|| "Invalid enabled state.".to_owned())?;
    Ok((reference, enabled))
}

fn parse_reorder_payload(
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<Vec<LineupReference>, String> {
    if is_json_content_type(headers) {
        let value: Value =
            serde_json::from_slice(body).map_err(|_| "Invalid JSON payload.".to_owned())?;
        let object = value
            .as_object()
            .ok_or_else(|| "Expected a JSON object.".to_owned())?;
        let list = object
            .get("references")
            .or_else(|| object.get("lineups"))
            .and_then(Value::as_array)
            .ok_or_else(|| "references must be an array.".to_owned())?;
        let mut references = Vec::with_capacity(list.len());
        for entry in list {
            let reference = parse_json_reference(entry)
                .ok_or_else(|| "Invalid lineup reference.".to_owned())?;
            references.push(reference);
        }
        return Ok(references);
    }

    let pairs = parse_form_pairs(body);
    let mut references = Vec::new();
    for (key, value) in pairs {
        match key.as_str() {
            "reference" => {
                let reference = parse_reference_token(&value)
                    .ok_or_else(|| "Invalid lineup reference.".to_owned())?;
                references.push(reference);
            }
            "references" => {
                for token in value.split(',').filter(|part| !part.trim().is_empty()) {
                    let reference = parse_reference_token(token)
                        .ok_or_else(|| "Invalid lineup reference.".to_owned())?;
                    references.push(reference);
                }
            }
            _ => {}
        }
    }
    Ok(references)
}

fn parse_json_reference(value: &Value) -> Option<LineupReference> {
    if let Some(token) = value.as_str() {
        return parse_reference_token(token);
    }
    let object = value.as_object()?;
    match object.get("kind").and_then(Value::as_str)? {
        "system" => object
            .get("key")
            .and_then(Value::as_str)
            .and_then(SystemLineupKey::parse)
            .map(LineupReference::System),
        "custom" => object
            .get("id")
            .and_then(Value::as_i64)
            .filter(|id| *id > 0)
            .map(LineupReference::Custom),
        _ => None,
    }
}

fn parse_form_pairs(body: &Bytes) -> Vec<(String, String)> {
    let raw = String::from_utf8_lossy(body);
    raw.split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((key, value)) => (percent_decode_form(key), percent_decode_form(value)),
            None => (percent_decode_form(pair), String::new()),
        })
        .collect()
}

fn percent_decode_form(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                output.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                if let (Some(high), Some(low)) =
                    (hex_digit(bytes[index + 1]), hex_digit(bytes[index + 2]))
                {
                    output.push((high << 4) | low);
                    index += 3;
                } else {
                    output.push(b'%');
                    index += 1;
                }
            }
            byte => {
                output.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&output).into_owned()
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn parse_positive_id(raw: &str) -> Option<i64> {
    if !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    raw.parse::<i64>().ok().filter(|id| *id > 0)
}
