use super::Failure;
use super::parse_positive_id;
use super::payloads::parse_editor_payload;
use super::responses::{
    GENERIC_SAVE_ERROR, failure_response, htmx_error_response, json_response,
    rejection_json_or_text, rejection_json_response, trigger_no_content,
};
use crate::features::lineups::manage_view::{LineupEditorSurface, LineupEditorView};
use crate::features::lineups::{
    Lineup, LineupErrorField, LineupReference, LineupRejection, LineupRejectionCode,
    SaveCustomLineup, read_lineup_management, save_custom_lineup,
};
use crate::features::watchlists::Watchlists;
use crate::http::{
    Representation, ResponseFormat, is_htmx_request, see_other_owned, with_api_vary,
};
use askama::Template;
use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;

#[derive(Template)]
#[template(path = "lineup-editor-form.html")]
struct LineupEditorFormFragment<'a> {
    form: &'a LineupEditorView,
}

#[derive(Deserialize, Default)]
pub(crate) struct SurfaceQuery {
    surface: Option<String>,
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
                trigger_no_content(json!({
                    "lineup-saved": {
                        "surface": surface.as_str(),
                        "id": saved_id,
                        "action": action,
                    }
                }))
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
