use super::{
    GENERIC_SAVE_ERROR, WebFailure, failure_response, rejection_json_response, rejection_response,
    render_html, render_htmx_fragment,
};
use crate::features::lineups::manage_view::{
    LineupEditorDraft, LineupEditorSurface, LineupEditorView,
};
use crate::features::lineups::{
    LineupError, LineupErrorField, LineupRejection, LineupRejectionCode, SaveCustomLineup,
    read_custom_lineup_edit_state, save_custom_lineup,
};
use crate::features::watchlists::Watchlists;
use crate::http::{
    ResponseFormat, WebClient, htmx_trigger_no_content, is_json_content_type, json_response,
    parse_form_bool, parse_positive_id, see_other_owned, tpl,
};
use axum::{
    body::Bytes,
    extract::{Path, Query, RawQuery, State},
    http::{HeaderMap, StatusCode},
    response::{Html, Response},
};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;

tpl!(LineupEditorFormFragment<'a>, "lineup-editor-form.html", form: &'a LineupEditorView);
tpl!(LineupEditorWatchlistsFragment<'a>, "lineup-editor-watchlists-response.html", form: &'a LineupEditorView, reset_filters: bool);

#[derive(Deserialize, Default)]
pub(crate) struct SurfaceQuery {
    surface: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct EditorJson {
    name: String,
    watchlist_ids: Vec<i64>,
    search: String,
    selected_only: bool,
    surface: Option<String>,
}

pub(crate) async fn new_lineup_form(
    State(lists): State<Watchlists>,
) -> Result<Html<String>, WebFailure> {
    let entries = load_entries(&lists).await.map_err(|e| {
        WebFailure::internal(
            "New lineup form read failed",
            e,
            "Unable to load watchlists.",
        )
    })?;
    let form =
        LineupEditorView::from_entries(None, LineupEditorDraft::default(), entries, None, None);
    render_html(
        &LineupEditorFormFragment { form: &form },
        "New lineup form render failed",
        "Unable to load lineup form.",
    )
}

pub(crate) async fn edit_lineup_form(
    State(lists): State<Watchlists>,
    Path(raw_id): Path<String>,
    Query(query): Query<SurfaceQuery>,
) -> Result<Html<String>, WebFailure> {
    let id = parse_positive_id(&raw_id).ok_or_else(WebFailure::not_found)?;
    let (identity, selected_ids) = read_custom_lineup_edit_state(&lists, id)
        .await
        .map_err(|e| {
            WebFailure::internal("Edit lineup form read failed", e, "Unable to load lineup.")
        })?
        .ok_or_else(WebFailure::not_found)?;
    let entries = load_entries(&lists).await.map_err(|e| {
        WebFailure::internal(
            "Edit lineup form read failed",
            e,
            "Unable to load watchlists.",
        )
    })?;
    let draft = LineupEditorDraft {
        name: identity.name,
        selected_ids,
        surface: LineupEditorSurface::parse(query.surface.as_deref()),
        ..Default::default()
    };
    let form = LineupEditorView::from_entries(Some(identity.id), draft, entries, None, None);
    render_html(
        &LineupEditorFormFragment { form: &form },
        "Edit lineup form render failed",
        "Unable to load lineup form.",
    )
}

pub(crate) async fn editor_watchlists(
    State(lists): State<Watchlists>,
    RawQuery(raw): RawQuery,
) -> Result<Html<String>, WebFailure> {
    let (mut draft, mut clear, mut seen) = (LineupEditorDraft::default(), false, HashSet::new());
    for (key, value) in form_urlencoded::parse(raw.as_deref().unwrap_or("").as_bytes()) {
        match key.as_ref() {
            "search" => draft.search = value.into_owned(),
            "selectedOnly" => draft.selected_only = matches!(value.as_ref(), "true" | "1" | "on"),
            "clear" => clear = matches!(value.as_ref(), "true" | "1"),
            "watchlistIds" => {
                if let Ok(id) = value.parse::<i64>()
                    && seen.insert(id)
                {
                    draft.selected_ids.push(id);
                }
            }
            _ => {}
        }
    }
    if clear {
        draft.search.clear();
        draft.selected_only = false;
    }
    let entries = load_entries(&lists).await.map_err(|e| {
        WebFailure::internal(
            "Lineup watchlist filter read failed",
            e,
            "Unable to filter watchlists.",
        )
    })?;
    let form = LineupEditorView::from_entries(None, draft, entries, None, None);
    render_html(
        &LineupEditorWatchlistsFragment {
            form: &form,
            reset_filters: clear,
        },
        "Lineup watchlist filter render failed",
        "Unable to filter watchlists.",
    )
}

pub(crate) async fn create_lineup_submit(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    save_submit(lists, None, format, headers, body).await
}

pub(crate) async fn edit_lineup_submit(
    State(lists): State<Watchlists>,
    Path(raw_id): Path<String>,
    format: ResponseFormat,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let client = WebClient::from(&headers, format);
    match parse_positive_id(&raw_id) {
        Some(id) => save_submit(lists, Some(id), format, headers, body).await,
        None => rejection_response(
            client,
            LineupRejection {
                code: LineupRejectionCode::NotFound,
                field: None,
                message: "Lineup not found.".into(),
            },
        ),
    }
}

async fn save_submit(
    lists: Watchlists,
    lineup_id: Option<i64>,
    format: ResponseFormat,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let client = WebClient::from(&headers, format);
    let draft = match parse_editor_payload(&headers, &body) {
        Ok(draft) => draft,
        Err(message) => return failure_response(client, StatusCode::BAD_REQUEST, message),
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
        Ok(saved_id) if client.htmx => htmx_trigger_no_content(&json!({
            "lineup-saved": {"surface": surface.as_str(), "id": saved_id, "action": if lineup_id.is_some() { "edit" } else { "create" }},
            "dialog-close": "#lineup-editor-dialog"
        })),
        Ok(saved_id) if client.is_json() => {
            json_response(StatusCode::OK, json!({"success": true, "id": saved_id}))
        }
        Ok(saved_id) => see_other_owned(if surface == LineupEditorSurface::Detail {
            format!("/rotations/custom/{saved_id}")
        } else {
            "/rotations".to_owned()
        }),
        Err(LineupError::Rejected(r)) if client.is_json() => rejection_json_response(&r),
        Err(LineupError::Database(e)) if client.is_json() => {
            eprintln!("Save lineup failed: {e}");
            failure_response(
                client,
                StatusCode::INTERNAL_SERVER_ERROR,
                GENERIC_SAVE_ERROR,
            )
        }
        Err(error) => {
            let (name_error, general_error) = match error {
                LineupError::Rejected(r) if r.field == Some(LineupErrorField::Name) => {
                    (Some(r.message), None)
                }
                LineupError::Rejected(r) => (None, Some(r.message)),
                LineupError::Database(e) => {
                    eprintln!("Save lineup failed: {e}");
                    (None, Some(GENERIC_SAVE_ERROR.into()))
                }
            };
            let entries = load_entries(&lists).await.unwrap_or_default();
            let form = LineupEditorView::from_entries(
                lineup_id,
                draft,
                entries,
                name_error,
                general_error,
            );
            render_htmx_fragment(
                &LineupEditorFormFragment { form: &form },
                StatusCode::OK,
                "Lineup editor render failed",
            )
        }
    }
}

fn parse_editor_payload(
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<LineupEditorDraft, &'static str> {
    if is_json_content_type(headers) {
        let p: EditorJson = serde_json::from_slice(body).map_err(|_| "Invalid JSON payload.")?;
        return Ok(LineupEditorDraft {
            name: p.name,
            selected_ids: p.watchlist_ids,
            search: p.search,
            selected_only: p.selected_only,
            surface: LineupEditorSurface::parse(p.surface.as_deref()),
        });
    }
    let (mut draft, mut seen) = (LineupEditorDraft::default(), HashSet::new());
    for (key, value) in form_urlencoded::parse(body) {
        match key.as_ref() {
            "name" => draft.name = value.into_owned(),
            "watchlistIds" if !value.is_empty() => {
                let id = value
                    .parse::<i64>()
                    .map_err(|_| "Invalid watchlist identifier.")?;
                if seen.insert(id) {
                    draft.selected_ids.push(id);
                }
            }
            "search" => draft.search = value.into_owned(),
            "selectedOnly" => draft.selected_only = parse_form_bool(&value).unwrap_or(false),
            "surface" => draft.surface = LineupEditorSurface::parse(Some(&value)),
            _ => {}
        }
    }
    Ok(draft)
}

async fn load_entries(lists: &Watchlists) -> Result<Vec<(i64, String, i64)>, sea_orm::DbErr> {
    Ok(lists
        .counted_records()
        .await?
        .into_iter()
        .map(|e| (e.watchlist.id, e.watchlist.name, e.total_items))
        .collect())
}
