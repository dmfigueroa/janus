use super::parse_positive_id;
use super::payloads::parse_editor_payload;
use super::responses::{
    ClientKind, GENERIC_SAVE_ERROR, WebFailure, failure_response, json_response,
    rejection_json_response, rejection_response, render_html, render_htmx_fragment,
    trigger_no_content,
};
use crate::features::lineups::manage_view::{
    LineupEditorDraft, LineupEditorSurface, LineupEditorView,
};
use crate::features::lineups::{
    LineupError, LineupErrorField, LineupRejection, LineupRejectionCode, SaveCustomLineup,
    read_custom_lineup_edit_state, save_custom_lineup,
};
use crate::features::watchlists::Watchlists;
use crate::http::{ResponseFormat, see_other_owned};
use askama::Template;
use axum::{
    body::Bytes,
    extract::{Path, Query, RawQuery, State},
    http::{HeaderMap, StatusCode},
    response::{Html, Response},
};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;

#[derive(Template)]
#[template(path = "lineup-editor-form.html")]
struct LineupEditorFormFragment<'a> {
    form: &'a LineupEditorView,
}

#[derive(Template)]
#[template(path = "lineup-editor-watchlists-response.html")]
struct LineupEditorWatchlistsFragment<'a> {
    form: &'a LineupEditorView,
    reset_filters: bool,
}

#[derive(Deserialize, Default)]
pub(crate) struct SurfaceQuery {
    surface: Option<String>,
}

pub(crate) async fn new_lineup_form(
    State(lists): State<Watchlists>,
) -> Result<Html<String>, WebFailure> {
    let watchlists = load_watchlist_entries(&lists).await.map_err(|error| {
        WebFailure::internal(
            "New lineup form read failed",
            error,
            "Unable to load watchlists.",
        )
    })?;
    let form = LineupEditorView::from_entries(
        None,
        LineupEditorDraft {
            name: String::new(),
            selected_ids: Vec::new(),
            search: String::new(),
            selected_only: false,
            surface: LineupEditorSurface::Manage,
        },
        watchlists,
        None,
        None,
    );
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
    let lineup_id = parse_positive_id(&raw_id).ok_or_else(WebFailure::not_found)?;
    let (identity, selected_ids) = read_custom_lineup_edit_state(&lists, lineup_id)
        .await
        .map_err(|error| {
            WebFailure::internal(
                "Edit lineup form read failed",
                error,
                "Unable to load lineup.",
            )
        })?
        .ok_or_else(WebFailure::not_found)?;
    let watchlists = load_watchlist_entries(&lists).await.map_err(|error| {
        WebFailure::internal(
            "Edit lineup form read failed",
            error,
            "Unable to load lineup.",
        )
    })?;
    let form = LineupEditorView::from_entries(
        Some(identity.id),
        LineupEditorDraft {
            name: identity.name,
            selected_ids,
            search: String::new(),
            selected_only: false,
            surface: LineupEditorSurface::parse(query.surface.as_deref()),
        },
        watchlists,
        None,
        None,
    );
    render_html(
        &LineupEditorFormFragment { form: &form },
        "Edit lineup form render failed",
        "Unable to load lineup form.",
    )
}

pub(crate) async fn editor_watchlists(
    State(lists): State<Watchlists>,
    RawQuery(raw_query): RawQuery,
) -> Result<Html<String>, WebFailure> {
    let mut search = String::new();
    let mut selected_only = false;
    let mut clear = false;
    let mut selected_ids = Vec::new();
    let mut seen = HashSet::new();
    if let Some(query) = raw_query {
        for (key, value) in form_urlencoded::parse(query.as_bytes()) {
            match key.as_ref() {
                "search" => search = value.into_owned(),
                "selectedOnly" => selected_only = matches!(value.as_ref(), "true" | "1" | "on"),
                "clear" => clear = matches!(value.as_ref(), "true" | "1"),
                "watchlistIds" => {
                    if let Ok(id) = value.parse::<i64>()
                        && seen.insert(id)
                    {
                        selected_ids.push(id);
                    }
                }
                _ => {}
            }
        }
    }
    if clear {
        search.clear();
        selected_only = false;
    }
    let watchlists = lists.counted_records().await.map_err(|error| {
        WebFailure::internal(
            "Lineup watchlist filter read failed",
            error,
            "Unable to filter watchlists.",
        )
    })?;
    let form = LineupEditorView::from_entries(
        None,
        LineupEditorDraft {
            name: String::new(),
            selected_ids,
            search,
            selected_only,
            surface: LineupEditorSurface::Manage,
        },
        watchlists
            .into_iter()
            .map(|entry| (entry.watchlist.id, entry.watchlist.name, entry.total_items)),
        None,
        None,
    );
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
    save_lineup_submit(lists, None, format, headers, body).await
}

pub(crate) async fn edit_lineup_submit(
    State(lists): State<Watchlists>,
    Path(raw_id): Path<String>,
    format: ResponseFormat,
    headers: HeaderMap,
    body: Bytes,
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
    save_lineup_submit(lists, Some(lineup_id), format, headers, body).await
}

async fn save_lineup_submit(
    lists: Watchlists,
    lineup_id: Option<i64>,
    format: ResponseFormat,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let client = ClientKind::detect(&headers, format);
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
        Ok(saved_id) => match client {
            ClientKind::Htmx => trigger_no_content(json!({
                "lineup-saved": {
                    "surface": surface.as_str(),
                    "id": saved_id,
                    "action": if lineup_id.is_some() { "edit" } else { "create" },
                },
                "dialog-close": "#lineup-editor-dialog"
            })),
            ClientKind::HtmlPage => see_other_owned(if surface == LineupEditorSurface::Detail {
                format!("/rotations/custom/{saved_id}")
            } else {
                "/rotations".to_owned()
            }),
            ClientKind::JsonApi => {
                json_response(StatusCode::OK, json!({ "success": true, "id": saved_id }))
            }
        },
        Err(LineupError::Rejected(rejection)) => match client {
            ClientKind::JsonApi => rejection_json_response(&rejection),
            ClientKind::Htmx | ClientKind::HtmlPage => {
                let (name_error, general_error) = match rejection.field {
                    Some(LineupErrorField::Name) => (Some(rejection.message), None),
                    None => (None, Some(rejection.message)),
                };
                render_failed_editor(&lists, lineup_id, draft, name_error, general_error).await
            }
        },
        Err(LineupError::Database(error)) => {
            eprintln!("Save lineup failed: {error}");
            match client {
                ClientKind::JsonApi => failure_response(
                    client,
                    StatusCode::INTERNAL_SERVER_ERROR,
                    GENERIC_SAVE_ERROR,
                ),
                ClientKind::Htmx | ClientKind::HtmlPage => {
                    render_failed_editor(
                        &lists,
                        lineup_id,
                        draft,
                        None,
                        Some(GENERIC_SAVE_ERROR.into()),
                    )
                    .await
                }
            }
        }
    }
}

async fn render_failed_editor(
    lists: &Watchlists,
    lineup_id: Option<i64>,
    draft: LineupEditorDraft,
    name_error: Option<String>,
    general_error: Option<String>,
) -> Response {
    let watchlists = load_watchlist_entries(lists).await.unwrap_or_default();
    let form =
        LineupEditorView::from_entries(lineup_id, draft, watchlists, name_error, general_error);
    render_htmx_fragment(
        &LineupEditorFormFragment { form: &form },
        StatusCode::OK,
        "Lineup editor render failed",
    )
}

async fn load_watchlist_entries(
    lists: &Watchlists,
) -> Result<Vec<(i64, String, i64)>, sea_orm::DbErr> {
    Ok(lists
        .counted_records()
        .await?
        .into_iter()
        .map(|entry| (entry.watchlist.id, entry.watchlist.name, entry.total_items))
        .collect())
}
