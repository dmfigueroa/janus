mod payloads;

pub use payloads::RemoveParentFields;

use super::remove::{
    ITEM_REMOVE_FAILED_MESSAGE, ItemRemoveForm, PARENT_REMOVE_FAILED_MESSAGE, RemovalLabels,
    RemovalResult,
};
use super::{WatchlistItem, Watchlists};
use crate::http::{FormOrJson, ResponseFormat};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::Response,
};
use payloads::{
    Client, ErrorJson, ItemDialogJson, ParentDialogJson, RemovedEvent, RemovedJson, json_response,
    render_form,
};

const ITEM_NOT_FOUND_MESSAGE: &str = "Watchlist item not found.";
const PARENT_UNAVAILABLE_MESSAGE: &str = "Parent removal is unavailable for this item.";

async fn load_item(
    lists: &Watchlists,
    watchlist_id: i64,
    item_id: i64,
    client: &Client,
    error_message: &'static str,
) -> Result<WatchlistItem, Response> {
    lists
        .item(watchlist_id, item_id)
        .await
        .map_err(|error| {
            eprintln!("Remove dialog read failed for {watchlist_id}/{item_id}: {error}");
            client.item_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                error_message,
                watchlist_id,
                item_id,
            )
        })?
        .ok_or_else(|| {
            client.item_error(
                StatusCode::NOT_FOUND,
                "not_found",
                ITEM_NOT_FOUND_MESSAGE,
                watchlist_id,
                item_id,
            )
        })
}

pub async fn remove_item_form(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Result<Response, Response> {
    let client = Client::from(&headers, format);
    let item = load_item(
        &lists,
        watchlist_id,
        item_id,
        &client,
        ITEM_REMOVE_FAILED_MESSAGE,
    )
    .await?;
    if client.is_json() {
        let labels = RemovalLabels::for_media_type(item.media_type);
        return Ok(json_response(
            StatusCode::OK,
            ItemDialogJson {
                watchlist_id: item.watchlist_id,
                watchlist_item_id: item.id,
                title: &item.title,
                label: labels.item,
            },
        ));
    }
    Ok(render_form(&ItemRemoveForm::for_item(&item)))
}

pub async fn remove_parent_form(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Result<Response, Response> {
    let client = Client::from(&headers, format);
    let item = load_item(
        &lists,
        watchlist_id,
        item_id,
        &client,
        PARENT_REMOVE_FAILED_MESSAGE,
    )
    .await?;
    let parent_id = item
        .parent_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| {
            client.item_error(
                StatusCode::BAD_REQUEST,
                "validation_error",
                PARENT_UNAVAILABLE_MESSAGE,
                watchlist_id,
                item_id,
            )
        })?;
    let parent_title = item
        .parent_title
        .as_deref()
        .filter(|title| !title.is_empty())
        .unwrap_or(&item.title);
    let preview = lists
        .parent_removal_preview(watchlist_id, parent_id)
        .await
        .inspect_err(|error| {
            eprintln!("Parent removal preview failed for {watchlist_id}/{parent_id}: {error}");
        })
        .ok()
        .flatten();
    if client.is_json() {
        let labels = RemovalLabels::for_media_type(item.media_type);
        return Ok(json_response(
            StatusCode::OK,
            ParentDialogJson {
                watchlist_id: item.watchlist_id,
                watchlist_item_id: item.id,
                parent_id,
                parent_title,
                label: labels.parent,
                count: preview.map(|value| value.count),
                watched_count: preview.map(|value| value.watched_count),
            },
        ));
    }
    Ok(render_form(&ItemRemoveForm::for_parent(
        &item,
        parent_id,
        parent_title,
        preview,
    )))
}

pub async fn remove_item_submit(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Result<Response, Response> {
    let client = Client::from(&headers, format);
    let result = lists
        .remove_item(watchlist_id, item_id)
        .await
        .map_err(|error| {
            eprintln!("Watchlist item removal failed for {watchlist_id}/{item_id}: {error}");
            client.item_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                ITEM_REMOVE_FAILED_MESSAGE,
                watchlist_id,
                item_id,
            )
        })?;
    let message = RemovalResult::item_message();
    Ok(client.removed(
        RemovedEvent {
            watchlist_id,
            watchlist_item_id: item_id,
            parent_id: None,
            removed_count: result.removed_count,
            message,
        },
        RemovedJson {
            success: true,
            code: "removed",
            message,
            watchlist_id,
            watchlist_item_id: Some(item_id),
            parent_id: None,
            removed_count: result.removed_count,
        },
    ))
}

pub async fn remove_parent_submit(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(fields): FormOrJson<RemoveParentFields>,
) -> Result<Response, Response> {
    let client = Client::from(&headers, format);
    let parent_id = fields
        .parent_id
        .filter(|id| !id.is_empty())
        .ok_or_else(|| {
            client.item_error(
                StatusCode::BAD_REQUEST,
                "validation_error",
                PARENT_UNAVAILABLE_MESSAGE,
                watchlist_id,
                item_id,
            )
        })?;
    let result = lists
        .remove_parent(watchlist_id, &parent_id)
        .await
        .map_err(|error| {
            eprintln!("Watchlist parent removal failed for {watchlist_id}/{parent_id}: {error}");
            client.error(
                StatusCode::INTERNAL_SERVER_ERROR,
                ErrorJson {
                    success: false,
                    code: "internal_error",
                    message: PARENT_REMOVE_FAILED_MESSAGE,
                    watchlist_id,
                    watchlist_item_id: None,
                    parent_id: Some(&parent_id),
                },
            )
        })?;
    let message = result.parent_message();
    Ok(client.removed(
        RemovedEvent {
            watchlist_id,
            watchlist_item_id: item_id,
            parent_id: Some(&parent_id),
            removed_count: result.removed_count,
            message: &message,
        },
        RemovedJson {
            success: true,
            code: "removed",
            message: &message,
            watchlist_id,
            watchlist_item_id: None,
            parent_id: Some(&parent_id),
            removed_count: result.removed_count,
        },
    ))
}
