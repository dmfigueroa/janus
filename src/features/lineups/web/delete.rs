use super::parse_positive_id;
use super::responses::{
    ClientKind, GENERIC_SAVE_ERROR, WebFailure, failure_response, json_response,
    rejection_response, render_html, render_htmx_fragment, trigger_no_content,
};
use crate::features::lineups::manage_view::LineupDeleteView;
use crate::features::lineups::{
    LineupError, LineupReference, LineupRejection, LineupRejectionCode, delete_lineup,
    read_custom_lineup_identity,
};
use crate::features::watchlists::Watchlists;
use crate::http::{ResponseFormat, see_other};
use askama::Template;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{Html, Response},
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
) -> Result<Html<String>, WebFailure> {
    let lineup_id = parse_positive_id(&raw_id).ok_or_else(WebFailure::not_found)?;
    let identity = read_custom_lineup_identity(&lists, lineup_id)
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
            ClientKind::Htmx => trigger_no_content(json!({
                "lineup-deleted": { "id": lineup_id },
                "dialog-close": "#lineup-delete-dialog"
            })),
            ClientKind::HtmlPage => see_other("/rotations"),
            ClientKind::JsonApi => json_response(StatusCode::OK, json!({ "success": true })),
        },
        Err(LineupError::Rejected(rejection)) => match client {
            ClientKind::Htmx => {
                let name = existing_lineup_name(&lists, lineup_id).await;
                render_delete_error(lineup_id, name, rejection.message)
            }
            ClientKind::HtmlPage | ClientKind::JsonApi => rejection_response(client, rejection),
        },
        Err(LineupError::Database(error)) => {
            eprintln!("Delete lineup failed for {lineup_id}: {error}");
            match client {
                ClientKind::Htmx => {
                    let name = existing_lineup_name(&lists, lineup_id).await;
                    render_delete_error(lineup_id, name, GENERIC_SAVE_ERROR.into())
                }
                ClientKind::HtmlPage | ClientKind::JsonApi => failure_response(
                    client,
                    StatusCode::INTERNAL_SERVER_ERROR,
                    GENERIC_SAVE_ERROR,
                ),
            }
        }
    }
}

async fn existing_lineup_name(lists: &Watchlists, lineup_id: i64) -> String {
    read_custom_lineup_identity(lists, lineup_id)
        .await
        .ok()
        .flatten()
        .map(|identity| identity.name)
        .unwrap_or_else(|| "this lineup".to_owned())
}

fn render_delete_error(lineup_id: i64, name: String, message: String) -> Response {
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
