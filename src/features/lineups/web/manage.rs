use super::{
    GENERIC_SAVE_ERROR, failure_response, rejection_response, rejection_status,
    render_htmx_fragment,
};
use crate::features::PrimaryNav;
use crate::features::lineups::manage_view::ManageLineupsView;
use crate::features::lineups::write::{LineupMoveDirection, move_lineup};
use crate::features::lineups::{
    LineupChanges, LineupError, LineupReference, read_lineup_overviews, read_lineups,
    reorder_lineups, rules::parse_json_reference, update_lineup,
};
use crate::features::watchlists::{Watchlists, mcp::lineups::list_envelope};
use crate::http::{
    FormOrJson, ResponseFormat, WebClient, htmx_error_response, is_json_content_type,
    json_response, parse_form_bool, see_other, set_header, tpl, with_api_vary,
};
use askama::Template;
use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;

tpl!(ManageLineupsPage<'a>, "rotations.html", view: &'a ManageLineupsView, nav: PrimaryNav);
tpl!(ManageLineupsFragment<'a>, "rotations-list.html", view: &'a ManageLineupsView);
tpl!(ReorderLineupsFragment<'a>, "rotations-reorder-response.html", view: &'a ManageLineupsView, status_message: Option<String>, reorder_error: Option<&'a str>);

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
    let client = WebClient::from(&headers, format);
    let fail = |ctx: &str, err: &dyn std::fmt::Display| {
        eprintln!("{ctx}: {err}");
        failure_response(
            client,
            StatusCode::INTERNAL_SERVER_ERROR,
            "Unable to load lineups.",
        )
    };
    if client.is_json() {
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
    let rendered = if client.htmx {
        ManageLineupsFragment { view: &view }.render()
    } else {
        ManageLineupsPage {
            view: &view,
            nav: PrimaryNav::none(),
        }
        .render()
    };
    rendered.map_or_else(
        |e| fail("Manage Lineups render failed", &e),
        |html| with_api_vary(Html(html).into_response()),
    )
}

pub(crate) async fn enable_lineup_submit(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let client = WebClient::from(&headers, format);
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
    if !client.htmx {
        return non_htmx_outcome(client, "Enable lineup failed", outcome);
    }
    htmx_overviews(&lists, "Enable lineup failed", outcome, |view, msg| {
        if let Some(row) =
            msg.and_then(|_| view.rows.iter_mut().find(|r| r.reference_token == token))
        {
            row.row_error = msg.map(str::to_owned);
        }
        render_htmx_fragment(
            &ManageLineupsFragment { view },
            StatusCode::OK,
            "Manage Lineups",
        )
    })
    .await
}

pub(crate) async fn reorder_lineups_submit(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let client = WebClient::from(&headers, format);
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
    let client = WebClient::from(&headers, format);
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
    client: WebClient,
    moved: Option<&str>,
    outcome: Result<(), LineupError>,
) -> Response {
    if !client.htmx {
        return non_htmx_outcome(client, "Reorder lineups failed", outcome);
    }
    htmx_overviews(lists, "Reorder lineups failed", outcome, |view, err| {
        let status_message = err.is_none().then(|| view.moved_status(moved)).flatten();
        let mut res = render_htmx_fragment(
            &ReorderLineupsFragment {
                view,
                status_message,
                reorder_error: err,
            },
            StatusCode::OK,
            "Manage Lineups reorder",
        );
        if let Some(msg) = err {
            set_header(&mut res, "x-janus-message", msg);
        }
        res
    })
    .await
}

async fn htmx_overviews(
    lists: &Watchlists,
    context: &str,
    outcome: Result<(), LineupError>,
    render: impl FnOnce(&mut ManageLineupsView, Option<&str>) -> Response,
) -> Response {
    let (status, error_msg) = match &outcome {
        Ok(()) => (StatusCode::OK, None),
        Err(LineupError::Rejected(r)) => (rejection_status(r.code), Some(r.message.as_str())),
        Err(LineupError::Database(e)) => {
            eprintln!("{context}: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, Some(GENERIC_SAVE_ERROR))
        }
    };
    let Ok(lineups) = read_lineup_overviews(lists).await else {
        return htmx_error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            error_msg.unwrap_or(GENERIC_SAVE_ERROR),
        );
    };
    let mut view = ManageLineupsView::from_lineups(&lineups);
    let mut response = render(&mut view, error_msg);
    if response.status() == StatusCode::OK {
        *response.status_mut() = status;
    }
    response
}

fn non_htmx_outcome(
    client: WebClient,
    context: &str,
    outcome: Result<(), LineupError>,
) -> Response {
    match outcome {
        Ok(()) if client.is_json() => json_response(StatusCode::OK, json!({"success": true})),
        Ok(()) => see_other("/rotations"),
        Err(LineupError::Rejected(r)) => rejection_response(client, r),
        Err(LineupError::Database(e)) => {
            eprintln!("{context}: {e}");
            failure_response(
                client,
                StatusCode::INTERNAL_SERVER_ERROR,
                GENERIC_SAVE_ERROR,
            )
        }
    }
}

fn parse_enable(
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<(LineupReference, bool), &'static str> {
    if is_json_content_type(headers) {
        let map: serde_json::Map<String, serde_json::Value> =
            serde_json::from_slice(body).map_err(|_| "Invalid JSON payload.")?;
        let enabled = map
            .get("enabled")
            .and_then(|v| v.as_bool())
            .ok_or("Invalid JSON payload.")?;
        return Ok((
            parse_json_reference(map.get("reference").ok_or("Invalid JSON payload.")?)?,
            enabled,
        ));
    }
    let (mut reference, mut enabled) = (None, None);
    for (k, v) in form_urlencoded::parse(body) {
        if k == "reference" {
            reference = v.parse().ok();
        } else if k == "enabled" {
            enabled = parse_form_bool(&v);
        }
    }
    Ok((
        reference.ok_or("Invalid lineup reference.")?,
        enabled.ok_or("Invalid enabled state.")?,
    ))
}

fn parse_reorder(
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<(Vec<LineupReference>, Option<String>), &'static str> {
    if is_json_content_type(headers) {
        let map: serde_json::Map<String, serde_json::Value> =
            serde_json::from_slice(body).map_err(|_| "Invalid JSON payload.")?;
        let items = map
            .get("references")
            .or_else(|| map.get("lineups"))
            .and_then(|v| v.as_array())
            .ok_or("Invalid JSON payload.")?;
        return Ok((
            items
                .iter()
                .map(parse_json_reference)
                .collect::<Result<_, _>>()?,
            None,
        ));
    }
    let (mut refs, mut moved) = (Vec::new(), None);
    for (k, v) in form_urlencoded::parse(body) {
        match k.as_ref() {
            "reference" => refs.push(v.parse()?),
            "references" => {
                for token in v.split(',').filter(|p| !p.trim().is_empty()) {
                    refs.push(token.parse()?);
                }
            }
            "moved" if !v.trim().is_empty() => moved = Some(v.into_owned()),
            _ => {}
        }
    }
    Ok((refs, moved))
}
