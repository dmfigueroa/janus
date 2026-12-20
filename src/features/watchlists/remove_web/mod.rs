use super::remove::{
    ITEM_REMOVE_FAILED_MESSAGE, ItemRemoveForm, PARENT_REMOVE_FAILED_MESSAGE, RemovalLabels,
    RemovalResult,
};
use super::{WatchlistItem, Watchlists};
use crate::http::{
    FormOrJson, ResponseFormat, htmx_notice_response, see_other_owned, with_api_vary,
};
use crate::http::{
    WebClient, htmx_oob_error, json_response, render_api_template as render_template,
};
use askama::Template;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::Response,
};
use serde::Deserialize;
use serde_json::{Value, json};

const ITEM_NOT_FOUND_MESSAGE: &str = "Watchlist item not found.";
const PARENT_UNAVAILABLE_MESSAGE: &str = "Parent removal is unavailable for this item.";
const NOT_FOUND_TRIGGER: &str =
    r##"{"dialog-close":"#item-remove-dialog","watchlist-item-removed":{}}"##;

#[derive(Template)]
#[template(path = "item-remove-form.html")]
struct ItemRemoveFormFragment<'a> {
    form: &'a ItemRemoveForm,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RemoveParentFields {
    parent_id: Option<String>,
}

fn remove_error(
    client: WebClient,
    status: StatusCode,
    code: &'static str,
    message: &'static str,
    watchlist_id: i64,
    target: (Option<i64>, Option<&str>),
) -> Response {
    let mut body =
        json!({ "success": false, "code": code, "message": message, "watchlistId": watchlist_id });
    if let Some(id) = target.0 {
        body["watchlistItemId"] = json!(id);
    }
    if let Some(id) = target.1 {
        body["parentId"] = json!(id);
    }
    let trigger = (status == StatusCode::NOT_FOUND).then_some(NOT_FOUND_TRIGGER);
    htmx_oob_error(
        client,
        status,
        body,
        "item-remove-error",
        "data-item-remove-error",
        message,
        trigger,
    )
}

fn item_error(
    client: WebClient,
    status: StatusCode,
    code: &'static str,
    message: &'static str,
    ids: (i64, i64),
) -> Response {
    remove_error(client, status, code, message, ids.0, (Some(ids.1), None))
}

fn removed_response(
    client: WebClient,
    ids: (i64, i64),
    parent_id: Option<&str>,
    removed_count: u64,
    message: &str,
) -> Response {
    let (watchlist_id, item_id) = ids;
    if client.htmx {
        let mut event = json!({
            "watchlistId": watchlist_id,
            "watchlistItemId": item_id,
            "removedCount": removed_count,
            "message": message,
        });
        if let Some(id) = parent_id {
            event["parentId"] = json!(id);
        }
        let trigger =
            json!({ "watchlist-item-removed": event, "dialog-close": "#item-remove-dialog" })
                .to_string();
        return htmx_notice_response(Some(&trigger), message);
    }
    if client.is_html() {
        return with_api_vary(see_other_owned(format!("/watchlists/{watchlist_id}")));
    }
    let mut body: Value = json!({
        "success": true,
        "code": "removed",
        "message": message,
        "watchlistId": watchlist_id,
        "removedCount": removed_count,
    });
    if let Some(id) = parent_id {
        body["parentId"] = json!(id);
    } else {
        body["watchlistItemId"] = json!(item_id);
    }
    json_response(StatusCode::OK, body)
}

async fn load_item(
    lists: &Watchlists,
    ids: (i64, i64),
    client: WebClient,
    error_message: &'static str,
) -> Result<WatchlistItem, Response> {
    lists
        .item(ids.0, ids.1)
        .await
        .map_err(|error| {
            eprintln!("Remove dialog read failed for {}/{}: {error}", ids.0, ids.1);
            item_error(
                client,
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                error_message,
                ids,
            )
        })?
        .ok_or_else(|| {
            item_error(
                client,
                StatusCode::NOT_FOUND,
                "not_found",
                ITEM_NOT_FOUND_MESSAGE,
                ids,
            )
        })
}

pub async fn remove_item_form(
    State(lists): State<Watchlists>,
    Path(ids): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Result<Response, Response> {
    let client = WebClient::from(&headers, format);
    let item = load_item(&lists, ids, client, ITEM_REMOVE_FAILED_MESSAGE).await?;
    if client.is_json() {
        return Ok(json_response(
            StatusCode::OK,
            json!({
                "watchlistId": item.watchlist_id,
                "watchlistItemId": item.id,
                "title": item.title,
                "label": RemovalLabels::for_media_type(item.media_type).item,
            }),
        ));
    }
    let form = ItemRemoveForm::for_item(&item);
    Ok(render_template(
        StatusCode::OK,
        ItemRemoveFormFragment { form: &form },
        "Unable to load removal dialog.",
    ))
}

pub async fn remove_parent_form(
    State(lists): State<Watchlists>,
    Path(ids): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Result<Response, Response> {
    let client = WebClient::from(&headers, format);
    let item = load_item(&lists, ids, client, PARENT_REMOVE_FAILED_MESSAGE).await?;
    let parent_id = item
        .parent_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| {
            item_error(
                client,
                StatusCode::BAD_REQUEST,
                "validation_error",
                PARENT_UNAVAILABLE_MESSAGE,
                ids,
            )
        })?;
    let parent_title = item
        .parent_title
        .as_deref()
        .filter(|title| !title.is_empty())
        .unwrap_or(&item.title);
    let preview = lists
        .parent_removal_preview(ids.0, parent_id)
        .await
        .inspect_err(|error| {
            eprintln!(
                "Parent removal preview failed for {}/{parent_id}: {error}",
                ids.0
            )
        })
        .ok()
        .flatten();
    if client.is_json() {
        return Ok(json_response(
            StatusCode::OK,
            json!({
                "watchlistId": item.watchlist_id,
                "watchlistItemId": item.id,
                "parentId": parent_id,
                "parentTitle": parent_title,
                "label": RemovalLabels::for_media_type(item.media_type).parent,
                "count": preview.map(|value| value.count),
                "watchedCount": preview.map(|value| value.watched_count),
            }),
        ));
    }
    let form = ItemRemoveForm::for_parent(&item, parent_id, parent_title, preview);
    Ok(render_template(
        StatusCode::OK,
        ItemRemoveFormFragment { form: &form },
        "Unable to load removal dialog.",
    ))
}

pub async fn remove_item_submit(
    State(lists): State<Watchlists>,
    Path(ids): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Result<Response, Response> {
    let client = WebClient::from(&headers, format);
    let result = lists.remove_item(ids.0, ids.1).await.map_err(|error| {
        eprintln!(
            "Watchlist item removal failed for {}/{}: {error}",
            ids.0, ids.1
        );
        item_error(
            client,
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            ITEM_REMOVE_FAILED_MESSAGE,
            ids,
        )
    })?;
    Ok(removed_response(
        client,
        ids,
        None,
        result.removed_count,
        RemovalResult::item_message(),
    ))
}

pub async fn remove_parent_submit(
    State(lists): State<Watchlists>,
    Path(ids): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(fields): FormOrJson<RemoveParentFields>,
) -> Result<Response, Response> {
    let client = WebClient::from(&headers, format);
    let parent_id = fields
        .parent_id
        .filter(|id| !id.is_empty())
        .ok_or_else(|| {
            item_error(
                client,
                StatusCode::BAD_REQUEST,
                "validation_error",
                PARENT_UNAVAILABLE_MESSAGE,
                ids,
            )
        })?;
    let result = lists
        .remove_parent(ids.0, &parent_id)
        .await
        .map_err(|error| {
            eprintln!(
                "Watchlist parent removal failed for {}/{parent_id}: {error}",
                ids.0
            );
            remove_error(
                client,
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                PARENT_REMOVE_FAILED_MESSAGE,
                ids.0,
                (None, Some(&parent_id)),
            )
        })?;
    Ok(removed_response(
        client,
        ids,
        Some(&parent_id),
        result.removed_count,
        &result.parent_message(),
    ))
}
