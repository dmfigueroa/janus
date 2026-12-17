use super::payloads::{parse_enable_payload, parse_reorder_payload};
use super::responses::{
    ClientKind, GENERIC_SAVE_ERROR, failure_response, htmx_error_response, json_response,
    rejection_response, rejection_status, render_htmx_fragment,
};
use crate::features::PrimaryNav;
use crate::features::lineups::manage_view::ManageLineupsView;
use crate::features::lineups::write::{LineupMoveDirection, move_lineup};
use crate::features::lineups::{
    LineupChanges, LineupError, read_lineup_overviews, read_lineups, reorder_lineups, update_lineup,
};
use crate::features::watchlists::Watchlists;
use crate::features::watchlists::mcp::lineups::list_envelope;
use crate::http::{FormOrJson, ResponseFormat, see_other, with_api_vary};
use askama::Template;
use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
};
use sea_orm::DbErr;
use serde::Deserialize;
use serde_json::json;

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
#[template(path = "rotations-reorder-response.html")]
struct ReorderLineupsFragment<'a> {
    view: &'a ManageLineupsView,
    status_message: Option<String>,
    reorder_error: Option<&'a str>,
}

pub(crate) async fn manage_lineups_page(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let client = ClientKind::detect(&headers, format);
    if client == ClientKind::JsonApi {
        return match read_lineups(&lists).await {
            Ok(lineups) => json_response(StatusCode::OK, list_envelope(&lineups)),
            Err(error) => manage_load_failure(client, &error),
        };
    }
    let lineups = match read_lineup_overviews(&lists).await {
        Ok(lineups) => lineups,
        Err(error) => return manage_load_failure(client, &error),
    };
    let view = ManageLineupsView::from_lineups(&lineups);
    let rendered = match client {
        ClientKind::Htmx => ManageLineupsFragment { view: &view }.render(),
        ClientKind::HtmlPage | ClientKind::JsonApi => ManageLineupsPage {
            view: &view,
            nav: PrimaryNav::none(),
        }
        .render(),
    };
    match rendered {
        Ok(html) => with_api_vary(Html(html).into_response()),
        Err(error) => {
            eprintln!("Manage Lineups render failed: {error}");
            failure_response(
                client,
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to load lineups.",
            )
        }
    }
}

fn manage_load_failure(client: ClientKind, error: &DbErr) -> Response {
    eprintln!("Manage Lineups failed: {error}");
    failure_response(
        client,
        StatusCode::INTERNAL_SERVER_ERROR,
        "Unable to load lineups.",
    )
}

pub(crate) async fn enable_lineup_submit(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let client = ClientKind::detect(&headers, format);
    let (reference, enabled) = match parse_enable_payload(&headers, &body) {
        Ok(parsed) => parsed,
        Err(message) => return failure_response(client, StatusCode::BAD_REQUEST, message),
    };
    let reference_token = reference.to_string();
    let outcome = update_lineup(
        &lists,
        reference,
        LineupChanges {
            name: None,
            enabled: Some(enabled),
        },
    )
    .await;
    enable_mutation_response(&lists, client, &reference_token, outcome).await
}

async fn enable_mutation_response(
    lists: &Watchlists,
    client: ClientKind,
    reference_token: &str,
    outcome: Result<(), LineupError>,
) -> Response {
    if client != ClientKind::Htmx {
        return manage_mutation_response(lists, client, "Enable lineup failed", outcome).await;
    }
    match outcome {
        Ok(()) => render_manage_list_response(lists, StatusCode::OK, None).await,
        Err(LineupError::Rejected(rejection)) => {
            let status = rejection_status(rejection.code);
            render_manage_list_response(lists, status, Some((reference_token, &rejection.message)))
                .await
        }
        Err(LineupError::Database(error)) => {
            eprintln!("Enable lineup failed: {error}");
            render_manage_list_response(
                lists,
                StatusCode::INTERNAL_SERVER_ERROR,
                Some((reference_token, GENERIC_SAVE_ERROR)),
            )
            .await
        }
    }
}

pub(crate) async fn reorder_lineups_submit(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let client = ClientKind::detect(&headers, format);
    let (references, moved) = match parse_reorder_payload(&headers, &body) {
        Ok(parsed) => parsed,
        Err(message) => return failure_response(client, StatusCode::BAD_REQUEST, message),
    };
    let outcome = reorder_lineups(&lists, &references).await;
    reorder_mutation_response(&lists, client, moved.as_deref(), outcome).await
}

#[derive(Deserialize)]
pub(crate) struct MoveLineupFields {
    reference: String,
    direction: LineupMoveDirection,
}

pub(crate) async fn move_lineup_submit(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(fields): FormOrJson<MoveLineupFields>,
) -> Response {
    let client = ClientKind::detect(&headers, format);
    let reference = match fields.reference.parse() {
        Ok(reference) => reference,
        Err(message) => return failure_response(client, StatusCode::BAD_REQUEST, message),
    };
    let outcome = move_lineup(&lists, reference, fields.direction).await;
    reorder_mutation_response(&lists, client, Some(&fields.reference), outcome).await
}

async fn reorder_mutation_response(
    lists: &Watchlists,
    client: ClientKind,
    moved: Option<&str>,
    outcome: Result<(), LineupError>,
) -> Response {
    if client != ClientKind::Htmx {
        return manage_mutation_response(lists, client, "Reorder lineups failed", outcome).await;
    }
    match outcome {
        Ok(()) => render_reorder_response(lists, StatusCode::OK, moved, None).await,
        Err(LineupError::Rejected(rejection)) => {
            let status = rejection_status(rejection.code);
            render_reorder_response(lists, status, None, Some(&rejection.message)).await
        }
        Err(LineupError::Database(error)) => {
            eprintln!("Reorder lineups failed: {error}");
            render_reorder_response(
                lists,
                StatusCode::INTERNAL_SERVER_ERROR,
                None,
                Some(GENERIC_SAVE_ERROR),
            )
            .await
        }
    }
}

async fn render_reorder_response(
    lists: &Watchlists,
    status: StatusCode,
    moved_reference: Option<&str>,
    reorder_error: Option<&str>,
) -> Response {
    match read_lineup_overviews(lists).await {
        Ok(lineups) => {
            let view = ManageLineupsView::from_lineups(&lineups);
            let status_message = view.moved_status(moved_reference);
            let mut response = render_htmx_fragment(
                &ReorderLineupsFragment {
                    view: &view,
                    status_message,
                    reorder_error,
                },
                status,
                "Manage Lineups reorder render failed",
            );
            if let Some(message) = reorder_error
                && let Ok(value) = axum::http::HeaderValue::from_str(message)
            {
                response.headers_mut().insert(
                    axum::http::HeaderName::from_static("x-janus-message"),
                    value,
                );
            }
            response
        }
        Err(error) => {
            eprintln!("Manage Lineups reorder reload failed: {error}");
            htmx_error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                reorder_error.unwrap_or(GENERIC_SAVE_ERROR),
            )
        }
    }
}

async fn manage_mutation_response(
    lists: &Watchlists,
    client: ClientKind,
    context: &str,
    outcome: Result<(), LineupError>,
) -> Response {
    match outcome {
        Ok(()) => match client {
            ClientKind::Htmx => render_manage_list_response(lists, StatusCode::OK, None).await,
            ClientKind::HtmlPage => see_other("/rotations"),
            ClientKind::JsonApi => json_response(StatusCode::OK, json!({ "success": true })),
        },
        Err(LineupError::Rejected(rejection)) => rejection_response(client, rejection),
        Err(LineupError::Database(error)) => {
            eprintln!("{context}: {error}");
            failure_response(
                client,
                StatusCode::INTERNAL_SERVER_ERROR,
                GENERIC_SAVE_ERROR,
            )
        }
    }
}

async fn render_manage_list_response(
    lists: &Watchlists,
    status: StatusCode,
    row_error: Option<(&str, &str)>,
) -> Response {
    match read_lineup_overviews(lists).await {
        Ok(lineups) => {
            let mut view = ManageLineupsView::from_lineups(&lineups);
            if let Some((reference, message)) = row_error
                && let Some(row) = view
                    .rows
                    .iter_mut()
                    .find(|row| row.reference_token == reference)
            {
                row.row_error = Some(message.to_owned());
            }
            render_htmx_fragment(
                &ManageLineupsFragment { view: &view },
                status,
                "Manage Lineups fragment render failed",
            )
        }
        Err(error) => {
            eprintln!("Manage Lineups reload failed: {error}");
            htmx_error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                row_error.map_or(GENERIC_SAVE_ERROR, |(_, message)| message),
            )
        }
    }
}
