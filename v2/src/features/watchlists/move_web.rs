use super::{
    ItemOrderMode, MediaType, Watchlists,
    addition::{InsertionIntent, InsertionPosition},
    format::format_count,
    movement::MoveSource,
    poster::poster_url,
};
use crate::http::{FormOrJson, Representation, ResponseFormat, see_other_owned};
use askama::Template;
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fmt::Write;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Destination {
    id: i64,
    name: String,
    total_items: usize,
    custom: bool,
}

impl Destination {
    fn total_items_label(&self) -> String {
        format_count(self.total_items)
    }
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
}

#[derive(Template)]
#[template(path = "item-move-error.html")]
struct MoveError<'a> {
    message: &'a str,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MoveFields {
    destination_watchlist_id: i64,
    position: Option<String>,
    reference_item_id: Option<i64>,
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
    format: ResponseFormat,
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
        Err(error) => return internal_error(format, &error),
    };
    if PARENT && item.parent_id.as_deref().is_none_or(str::is_empty) {
        return error(
            format,
            StatusCode::BAD_REQUEST,
            "validation_error",
            "Parent movement is unavailable for this item.",
        );
    }

    let mut summaries = match lists.all_summaries().await {
        Ok(summaries) => summaries,
        Err(error) => return internal_error(format, &error),
    };
    summaries.sort_by(|left, right| {
        right
            .watchlist
            .created_at
            .cmp(&left.watchlist.created_at)
            .then_with(|| right.watchlist.id.cmp(&left.watchlist.id))
    });
    let destinations = summaries
        .into_iter()
        .filter(|summary| summary.watchlist.id != watchlist_id)
        .map(|summary| Destination {
            id: summary.watchlist.id,
            name: summary.watchlist.name,
            total_items: summary.stats.total_items,
            custom: summary.watchlist.item_order_mode == ItemOrderMode::Custom,
        })
        .collect();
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
    };
    let response = match format.representation() {
        Representation::Json => Json(form).into_response(),
        _ => render(format, form),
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
        .move_items(
            source,
            fields.destination_watchlist_id,
            &InsertionIntent {
                position,
                reference_item_id: fields.reference_item_id,
            },
        )
        .await;

    if !result.success() {
        let status = match result.code() {
            "internal_error" => StatusCode::INTERNAL_SERVER_ERROR,
            "not_found" => StatusCode::NOT_FOUND,
            "duplicate" => StatusCode::CONFLICT,
            _ => StatusCode::BAD_REQUEST,
        };
        if crate::http::is_htmx_request(&headers) && !status.is_server_error() {
            return vary(
                format,
                render(
                    format,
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
    let response = if crate::http::is_htmx_request(&headers) {
        let mut response = StatusCode::NO_CONTENT.into_response();
        let event = ascii_json(&json!({ "watchlist-item-moved": outcome }).to_string());
        if let Ok(value) = HeaderValue::from_str(&event) {
            response.headers_mut().insert("hx-trigger", value);
        }
        response
    } else if format.representation() == Representation::Json {
        Json(outcome).into_response()
    } else {
        see_other_owned(format!("/watchlists/{watchlist_id}"))
    };
    vary(format, response)
}

fn ascii_json(json: &str) -> String {
    let mut escaped = String::with_capacity(json.len());
    for unit in json.encode_utf16() {
        if let Ok(ascii @ 0..=127) = u8::try_from(unit) {
            escaped.push(char::from(ascii));
        } else {
            let _ = write!(escaped, "\\u{unit:04x}");
        }
    }
    escaped
}

fn render(format: ResponseFormat, template: impl Template) -> Response {
    match template.render() {
        Ok(markup) => Html(markup).into_response(),
        Err(error) => internal_error(format, &error),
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
