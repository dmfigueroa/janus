use super::payloads::{parse_enable_payload, parse_reorder_payload};
use super::responses::{
    GENERIC_SAVE_ERROR, failure_response, htmx_error_response, json_response,
    rejection_json_or_text,
};
use crate::features::PrimaryNav;
use crate::features::lineups::manage_view::ManageLineupsView;
use crate::features::lineups::{LineupChanges, read_lineups, reorder_lineups, update_lineup};
use crate::features::watchlists::Watchlists;
use crate::features::watchlists::mcp::lineups::list_envelope;
use crate::http::{Representation, ResponseFormat, is_htmx_request, see_other, with_api_vary};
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
