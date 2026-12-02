use super::payloads::{parse_enable_payload, parse_reorder_payload};
use super::responses::{
    ClientKind, GENERIC_SAVE_ERROR, failure_response, htmx_error_response, json_response,
    rejection_response, render_htmx_fragment,
};
use crate::features::PrimaryNav;
use crate::features::lineups::manage_view::ManageLineupsView;
use crate::features::lineups::{
    LineupChanges, LineupError, read_lineups, reorder_lineups, update_lineup,
};
use crate::features::watchlists::Watchlists;
use crate::features::watchlists::mcp::lineups::list_envelope;
use crate::http::{ResponseFormat, see_other, with_api_vary};
use askama::Template;
use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
};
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

pub(crate) async fn manage_lineups_page(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let client = ClientKind::detect(&headers, format);
    let lineups = match read_lineups(&lists).await {
        Ok(lineups) => lineups,
        Err(error) => {
            eprintln!("Manage Lineups failed: {error}");
            return failure_response(
                client,
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to load lineups.",
            );
        }
    };
    if client == ClientKind::JsonApi {
        return json_response(StatusCode::OK, list_envelope(&lineups));
    }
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
    let outcome = update_lineup(
        &lists,
        reference,
        LineupChanges {
            name: None,
            enabled: Some(enabled),
        },
    )
    .await;
    manage_mutation_response(&lists, client, "Enable lineup failed", outcome).await
}

pub(crate) async fn reorder_lineups_submit(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let client = ClientKind::detect(&headers, format);
    let references = match parse_reorder_payload(&headers, &body) {
        Ok(references) => references,
        Err(message) => return failure_response(client, StatusCode::BAD_REQUEST, message),
    };
    let outcome = reorder_lineups(&lists, &references).await;
    manage_mutation_response(&lists, client, "Reorder lineups failed", outcome).await
}

async fn manage_mutation_response(
    lists: &Watchlists,
    client: ClientKind,
    context: &str,
    outcome: Result<(), LineupError>,
) -> Response {
    match outcome {
        Ok(()) => match client {
            ClientKind::Htmx => render_manage_list_response(lists).await,
            ClientKind::HtmlPage => see_other("/v2/rotations"),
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

async fn render_manage_list_response(lists: &Watchlists) -> Response {
    match read_lineups(lists).await {
        Ok(lineups) => {
            let view = ManageLineupsView::from_lineups(&lineups);
            render_htmx_fragment(
                &ManageLineupsFragment { view: &view },
                StatusCode::OK,
                "Manage Lineups fragment render failed",
            )
        }
        Err(error) => {
            eprintln!("Manage Lineups reload failed: {error}");
            htmx_error_response(StatusCode::INTERNAL_SERVER_ERROR, GENERIC_SAVE_ERROR)
        }
    }
}
