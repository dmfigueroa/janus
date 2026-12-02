use super::Failure;
use super::parse_positive_id;
use super::responses::{
    GENERIC_SAVE_ERROR, failure_response, htmx_error_response, json_response,
    rejection_json_or_text, trigger_no_content,
};
use crate::features::lineups::manage_view::LineupDeleteView;
use crate::features::lineups::{
    Lineup, LineupReference, LineupRejection, LineupRejectionCode, delete_lineup, read_lineup,
};
use crate::features::watchlists::Watchlists;
use crate::http::{Representation, ResponseFormat, is_htmx_request, see_other, with_api_vary};
use askama::Template;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde_json::json;

#[derive(Template)]
#[template(path = "lineup-delete-form.html")]
struct LineupDeleteFormFragment<'a> {
    form: &'a LineupDeleteView,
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
