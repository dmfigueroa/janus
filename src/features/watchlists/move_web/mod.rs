use super::format::format_count;
use super::{
    ItemOrderMode, MediaType, Watchlists,
    addition::{InsertionIntent, InsertionPosition},
    movement::MoveSource,
    poster_url,
};
use crate::http::{
    FormOrJson, Representation, ResponseFormat, htmx_notice_response, is_htmx_request,
    see_other_owned,
};
use askama::Template;
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MoveFields {
    destination_watchlist_id: i64,
    position: Option<String>,
    reference_item_id: Option<i64>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct MoveQuery {
    q: String,
    destination_watchlist_id: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Destination {
    id: i64,
    name: String,
    total_items: i64,
    custom: bool,
}

impl Destination {
    fn total_items_label(&self) -> String {
        format_count(self.total_items)
    }

    fn is_selected(&self, selected_id: &Option<i64>) -> bool {
        *selected_id == Some(self.id)
    }
}

#[derive(Template)]
#[template(path = "item-move-options.html")]
struct MoveOptions<'a> {
    query: &'a str,
    selected_id: Option<i64>,
    destinations: &'a [Destination],
}

#[derive(Template, Serialize)]
#[template(path = "item-move-form.html")]
#[serde(rename_all = "camelCase")]
struct MoveForm {
    action: String,
    title: &'static str,
    description: &'static str,
    item_title: String,
    media: &'static str,
    poster: String,
    destinations: Vec<Destination>,
    #[serde(skip)]
    query: String,
    #[serde(skip)]
    selected_id: Option<i64>,
}

#[derive(Template)]
#[template(path = "item-move-error.html")]
struct MoveError<'a> {
    message: &'a str,
}

pub(super) const fn parent_label(media_type: MediaType) -> &'static str {
    match media_type {
        MediaType::Episode => "Move show",
        MediaType::Comic => "Move volume",
        _ => "Move group",
    }
}

pub(crate) async fn form<const PARENT: bool>(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    Query(query): Query<MoveQuery>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let item = match lists.item(watchlist_id, item_id).await {
        Ok(Some(item)) => item,
        Ok(None) => {
            return error(
                format,
                StatusCode::NOT_FOUND,
                "not_found",
                "Watchlist item not found.",
            );
        }
        Err(failure) => return internal_error(format, &failure),
    };
    if PARENT && item.parent_id.as_deref().is_none_or(str::is_empty) {
        return error(
            format,
            StatusCode::BAD_REQUEST,
            "validation_error",
            "Parent movement is unavailable for this item.",
        );
    }
    let summaries = match lists
        .counted_records_for_move(watchlist_id, &query.q.trim().to_lowercase())
        .await
    {
        Ok(summaries) => summaries,
        Err(failure) => return internal_error(format, &failure),
    };
    let destinations: Vec<Destination> = summaries
        .into_iter()
        .map(|summary| Destination {
            id: summary.watchlist.id,
            name: summary.watchlist.name,
            total_items: summary.total_items,
            custom: summary.watchlist.item_order_mode == ItemOrderMode::Custom,
        })
        .collect();
    if headers
        .get("hx-target")
        .is_some_and(|value| value == "item-move-options-wrap")
    {
        return vary(
            format,
            render_status(
                format,
                StatusCode::OK,
                MoveOptions {
                    query: &query.q,
                    selected_id: query.destination_watchlist_id,
                    destinations: &destinations,
                },
            ),
        );
    }
    let (operation, title, description) = if PARENT {
        (
            "move-parent",
            parent_label(item.media_type),
            "Select a watchlist to move this group to.",
        )
    } else {
        (
            "move",
            "Move to another watchlist",
            "Select a watchlist to move this item to.",
        )
    };
    let form = MoveForm {
        action: format!("/watchlists/{watchlist_id}/items/{item_id}/{operation}"),
        title,
        description,
        item_title: item.title,
        media: item.media_type.as_str(),
        poster: poster_url(
            item.poster_path.as_deref().unwrap_or_default(),
            "https://image.tmdb.org/t/p/w92/",
        ),
        destinations,
        query: query.q,
        selected_id: query.destination_watchlist_id,
    };
    let response = match format.representation() {
        Representation::Json => Json(form).into_response(),
        _ => render_status(format, StatusCode::OK, form),
    };
    vary(format, response)
}

pub(crate) async fn submit<const PARENT: bool>(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(fields): FormOrJson<MoveFields>,
) -> Response {
    let position = match fields.position.as_deref().map(InsertionPosition::parse) {
        Some(None) => {
            return error(
                format,
                StatusCode::BAD_REQUEST,
                "validation_error",
                "Invalid insertion position.",
            );
        }
        Some(Some(position)) => Some(position),
        None => None,
    };
    let insertion = match InsertionIntent::from_parts(position, fields.reference_item_id) {
        Ok(insertion) => insertion,
        Err(message) => {
            return error(
                format,
                StatusCode::BAD_REQUEST,
                "invalid_reference",
                message,
            );
        }
    };
    let source = if PARENT {
        MoveSource::ParentFromItem {
            watchlist_id,
            item_id,
        }
    } else {
        MoveSource::Item {
            watchlist_id: Some(watchlist_id),
            item_id,
        }
    };
    let result = lists
        .move_items(source, fields.destination_watchlist_id, insertion)
        .await;
    if !result.success() {
        let status = match result.code() {
            "internal_error" => StatusCode::INTERNAL_SERVER_ERROR,
            "not_found" => StatusCode::NOT_FOUND,
            "duplicate" => StatusCode::CONFLICT,
            _ => StatusCode::BAD_REQUEST,
        };
        if is_htmx_request(&headers) {
            let html_status = if status.is_server_error() {
                status
            } else {
                StatusCode::OK
            };
            return vary(
                format,
                render_status(
                    format,
                    html_status,
                    MoveError {
                        message: &result.message(),
                    },
                ),
            );
        }
        return error(format, status, result.code(), &result.message());
    }
    let outcome = json!({
        "success": true,
        "code": result.code(),
        "message": result.message(),
        "watchlistId": watchlist_id,
        "watchlistItemId": item_id,
        "destinationWatchlistId": fields.destination_watchlist_id,
        "affectedCount": result.affected_count(),
    });
    let response = if is_htmx_request(&headers) {
        let event = json!({ "watchlist-item-moved": outcome, "dialog-close": "#item-move-dialog" })
            .to_string();
        htmx_notice_response(Some(&event), &result.message())
    } else if format.representation() == Representation::Json {
        Json(outcome).into_response()
    } else {
        see_other_owned(format!("/watchlists/{watchlist_id}"))
    };
    vary(format, response)
}

fn render_status(format: ResponseFormat, status: StatusCode, template: impl Template) -> Response {
    match template.render() {
        Ok(markup) => (status, Html(markup)).into_response(),
        Err(failure) => internal_error(format, &failure),
    }
}

fn internal_error(format: ResponseFormat, failure: &impl std::fmt::Display) -> Response {
    eprintln!("Watchlist move request failed: {failure}");
    error(
        format,
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal_error",
        "Unable to move watchlist items. Please try again.",
    )
}

fn error(format: ResponseFormat, status: StatusCode, code: &str, message: &str) -> Response {
    let response = match format.representation() {
        Representation::Json => (
            status,
            Json(json!({ "success": false, "code": code, "message": message })),
        )
            .into_response(),
        _ => (status, message.to_owned()).into_response(),
    };
    vary(format, response)
}

fn vary(format: ResponseFormat, mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::VARY, HeaderValue::from_static(format.vary()));
    response
}
