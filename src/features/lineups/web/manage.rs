use super::responses::{
    ClientKind, GENERIC_SAVE_ERROR, failure_response, htmx_error_response, json_response,
    parse_enable, parse_reorder, rejection_response, rejection_status, render_htmx_fragment,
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
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
};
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

#[derive(Deserialize)]
pub(crate) struct MoveLineupFields {
    reference: String,
    direction: LineupMoveDirection,
}

pub(crate) async fn manage_lineups_page(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let client = ClientKind::detect(&headers, format);
    let fail = |context: &str, error: &dyn std::fmt::Display| {
        eprintln!("{context}: {error}");
        failure_response(
            client,
            StatusCode::INTERNAL_SERVER_ERROR,
            "Unable to load lineups.",
        )
    };
    if client == ClientKind::JsonApi {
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
    let rendered = if client == ClientKind::Htmx {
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
        Err(error) => fail("Manage Lineups render failed", &error),
    }
}

pub(crate) async fn enable_lineup_submit(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let client = ClientKind::detect(&headers, format);
    let (reference, enabled) = match parse_enable(&headers, &body) {
        Ok(parsed) => parsed,
        Err(message) => return failure_response(client, StatusCode::BAD_REQUEST, message),
    };
    let token = reference.to_string();
    let outcome = update_lineup(
        &lists,
        reference,
        LineupChanges {
            name: None,
            enabled: Some(enabled),
        },
    )
    .await;
    if client != ClientKind::Htmx {
        return non_htmx_outcome(client, "Enable lineup failed", outcome);
    }
    let (status, row_error) = htmx_outcome_status("Enable lineup failed", &outcome);
    let Ok(lineups) = read_lineup_overviews(&lists).await else {
        return htmx_error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            row_error.unwrap_or(GENERIC_SAVE_ERROR),
        );
    };
    let mut view = ManageLineupsView::from_lineups(&lineups);
    if let Some(msg) = row_error
        && let Some(row) = view.rows.iter_mut().find(|r| r.reference_token == token)
    {
        row.row_error = Some(msg.to_owned());
    }
    render_htmx_fragment(
        &ManageLineupsFragment { view: &view },
        status,
        "Manage Lineups fragment render failed",
    )
}

fn htmx_outcome_status<'a>(
    context: &str,
    outcome: &'a Result<(), LineupError>,
) -> (StatusCode, Option<&'a str>) {
    match outcome {
        Ok(()) => (StatusCode::OK, None),
        Err(LineupError::Rejected(r)) => (rejection_status(r.code), Some(r.message.as_str())),
        Err(LineupError::Database(error)) => {
            eprintln!("{context}: {error}");
            (StatusCode::INTERNAL_SERVER_ERROR, Some(GENERIC_SAVE_ERROR))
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
    match parse_reorder(&headers, &body) {
        Ok((refs, moved)) => {
            reorder_response(
                &lists,
                client,
                moved.as_deref(),
                reorder_lineups(&lists, &refs).await,
            )
            .await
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
    let client = ClientKind::detect(&headers, format);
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
    client: ClientKind,
    moved: Option<&str>,
    outcome: Result<(), LineupError>,
) -> Response {
    if client != ClientKind::Htmx {
        return non_htmx_outcome(client, "Reorder lineups failed", outcome);
    }
    let (status, reorder_error) = htmx_outcome_status("Reorder lineups failed", &outcome);
    let Ok(lineups) = read_lineup_overviews(lists).await else {
        return htmx_error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            reorder_error.unwrap_or(GENERIC_SAVE_ERROR),
        );
    };
    let view = ManageLineupsView::from_lineups(&lineups);
    let status_message = reorder_error
        .is_none()
        .then(|| view.moved_status(moved))
        .flatten();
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
        && let Ok(value) = HeaderValue::from_str(message)
    {
        response
            .headers_mut()
            .insert(HeaderName::from_static("x-janus-message"), value);
    }
    response
}

fn non_htmx_outcome(
    client: ClientKind,
    context: &str,
    outcome: Result<(), LineupError>,
) -> Response {
    match outcome {
        Ok(()) => match client {
            ClientKind::HtmlPage => see_other("/rotations"),
            _ => json_response(StatusCode::OK, json!({ "success": true })),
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
