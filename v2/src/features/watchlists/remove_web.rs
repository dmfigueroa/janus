use super::remove::{
    ITEM_REMOVE_FAILED_MESSAGE, ItemRemoveForm, PARENT_REMOVE_FAILED_MESSAGE, RemovalLabels,
    RemovalResult,
};
use super::{WatchlistItem, Watchlists};
use crate::http::{
    FormOrJson, Representation, ResponseFormat, is_htmx_request, see_other_owned, with_api_vary,
};
use askama::Template;
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};

const ITEM_NOT_FOUND_MESSAGE: &str = "Watchlist item not found.";
const PARENT_UNAVAILABLE_MESSAGE: &str = "Parent removal is unavailable for this item.";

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

struct Client {
    htmx: bool,
    format: ResponseFormat,
}

impl Client {
    fn from(headers: &HeaderMap, format: ResponseFormat) -> Self {
        Self {
            htmx: is_htmx_request(headers),
            format,
        }
    }

    fn is_json(&self) -> bool {
        !self.htmx && self.format.representation() == Representation::Json
    }

    fn error(
        &self,
        status: StatusCode,
        code: &'static str,
        message: &'static str,
        context: Value,
    ) -> Response {
        if self.is_json() {
            let mut body = json!({ "success": false, "code": code, "message": message });
            if let (Some(target), Some(extra)) = (body.as_object_mut(), context.as_object()) {
                for (key, value) in extra {
                    target.insert(key.clone(), value.clone());
                }
            }
            return json_response(status, body);
        }
        let mut response = (status, message).into_response();
        if let Ok(value) = HeaderValue::from_str(message) {
            response
                .headers_mut()
                .insert(HeaderName::from_static("x-janus-message"), value);
        }
        with_api_vary(response)
    }

    fn removed(&self, watchlist_id: i64, payload: Value) -> Response {
        if self.htmx {
            let mut response = StatusCode::NO_CONTENT.into_response();
            let trigger = json!({ "watchlist-item-removed": payload }).to_string();
            if let Ok(value) = HeaderValue::from_str(&trigger) {
                response
                    .headers_mut()
                    .insert(HeaderName::from_static("hx-trigger"), value);
            }
            return with_api_vary(response);
        }
        if self.format.representation() == Representation::Html {
            return with_api_vary(see_other_owned(format!("/v2/watchlists/{watchlist_id}")));
        }
        let mut body = payload;
        if let Some(map) = body.as_object_mut() {
            map.insert("success".into(), json!(true));
            map.insert("code".into(), json!("removed"));
        }
        json_response(StatusCode::OK, body)
    }
}

fn json_response(status: StatusCode, body: Value) -> Response {
    with_api_vary((status, Json(body)).into_response())
}

fn render_form(form: &ItemRemoveForm) -> Response {
    match (ItemRemoveFormFragment { form }).render() {
        Ok(html) => with_api_vary((StatusCode::OK, Html(html)).into_response()),
        Err(error) => {
            eprintln!("Item remove dialog render failed: {error}");
            with_api_vary(
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Unable to load removal dialog.",
                )
                    .into_response(),
            )
        }
    }
}

async fn load_item(
    lists: &Watchlists,
    watchlist_id: i64,
    item_id: i64,
    client: &Client,
    error_message: &'static str,
) -> Result<WatchlistItem, Response> {
    let context = json!({ "watchlistId": watchlist_id, "watchlistItemId": item_id });
    match lists.item(watchlist_id, item_id).await {
        Ok(Some(item)) => Ok(item),
        Ok(None) => Err(client.error(
            StatusCode::NOT_FOUND,
            "not_found",
            ITEM_NOT_FOUND_MESSAGE,
            context,
        )),
        Err(error) => {
            eprintln!("Remove dialog read failed for {watchlist_id}/{item_id}: {error}");
            Err(client.error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                error_message,
                context,
            ))
        }
    }
}

pub async fn remove_item_form(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let client = Client::from(&headers, format);
    let item = match load_item(
        &lists,
        watchlist_id,
        item_id,
        &client,
        ITEM_REMOVE_FAILED_MESSAGE,
    )
    .await
    {
        Ok(item) => item,
        Err(response) => return response,
    };
    if client.is_json() {
        let labels = RemovalLabels::for_media_type(item.media_type);
        return json_response(
            StatusCode::OK,
            json!({
                "watchlistId": item.watchlist_id,
                "watchlistItemId": item.id,
                "title": item.title,
                "label": labels.item,
            }),
        );
    }
    render_form(&ItemRemoveForm::for_item(&item))
}

pub async fn remove_parent_form(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let client = Client::from(&headers, format);
    let item = match load_item(
        &lists,
        watchlist_id,
        item_id,
        &client,
        PARENT_REMOVE_FAILED_MESSAGE,
    )
    .await
    {
        Ok(item) => item,
        Err(response) => return response,
    };
    let Some(parent_id) = item.parent_id.as_deref().filter(|id| !id.is_empty()) else {
        return client.error(
            StatusCode::BAD_REQUEST,
            "validation_error",
            PARENT_UNAVAILABLE_MESSAGE,
            json!({ "watchlistId": watchlist_id, "watchlistItemId": item_id }),
        );
    };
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
        .ok();
    if client.is_json() {
        let labels = RemovalLabels::for_media_type(item.media_type);
        return json_response(
            StatusCode::OK,
            json!({
                "watchlistId": item.watchlist_id,
                "watchlistItemId": item.id,
                "parentId": parent_id,
                "parentTitle": parent_title,
                "label": labels.parent,
                "count": preview.map(|value| value.count),
                "watchedCount": preview.map(|value| value.watched_count),
            }),
        );
    }
    render_form(&ItemRemoveForm::for_parent(
        &item,
        parent_id,
        parent_title,
        preview,
    ))
}

pub async fn remove_item_submit(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let client = Client::from(&headers, format);
    match lists.remove_item(watchlist_id, item_id).await {
        Ok(result) => client.removed(
            watchlist_id,
            json!({
                "watchlistId": watchlist_id,
                "watchlistItemId": item_id,
                "removedCount": result.removed_count,
                "message": RemovalResult::item_message(),
            }),
        ),
        Err(error) => {
            eprintln!("Watchlist item removal failed for {watchlist_id}/{item_id}: {error}");
            client.error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                ITEM_REMOVE_FAILED_MESSAGE,
                json!({ "watchlistId": watchlist_id, "watchlistItemId": item_id }),
            )
        }
    }
}

pub async fn remove_parent_submit(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(fields): FormOrJson<RemoveParentFields>,
) -> Response {
    let client = Client::from(&headers, format);
    let Some(parent_id) = fields.parent_id.filter(|id| !id.is_empty()) else {
        return client.error(
            StatusCode::BAD_REQUEST,
            "validation_error",
            PARENT_UNAVAILABLE_MESSAGE,
            json!({ "watchlistId": watchlist_id, "watchlistItemId": item_id }),
        );
    };
    match lists.remove_parent(watchlist_id, &parent_id).await {
        Ok(result) => client.removed(
            watchlist_id,
            json!({
                "watchlistId": watchlist_id,
                "watchlistItemId": item_id,
                "parentId": parent_id,
                "removedCount": result.removed_count,
                "message": result.parent_message(),
            }),
        ),
        Err(error) => {
            eprintln!("Watchlist parent removal failed for {watchlist_id}/{parent_id}: {error}");
            client.error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                PARENT_REMOVE_FAILED_MESSAGE,
                json!({ "watchlistId": watchlist_id, "parentId": parent_id }),
            )
        }
    }
}
