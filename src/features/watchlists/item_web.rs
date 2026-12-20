use super::format::format_count;
use super::write::{
    ITEM_REMOVE_FAILED_MESSAGE, ItemRemoveForm, PARENT_REMOVE_FAILED_MESSAGE, RemovalLabels, RemovalResult,
};
use super::{
    ItemOrderMode, MediaType, WatchlistItem, Watchlists,
    addition::{InsertionIntent, InsertionPosition},
    movement::MoveSource,
    poster_url,
};
use crate::http::{
    FormOrJson, Representation, ResponseFormat, WebClient, htmx_notice_response, htmx_oob_error, is_htmx_request,
    json_response, render_api_template as render_template, see_other_owned, tpl, vary_response, with_api_vary,
};
use askama::Template;
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const ITEM_NOT_FOUND_MESSAGE: &str = "Watchlist item not found.";
const PARENT_UNAVAILABLE_MESSAGE: &str = "Parent removal is unavailable for this item.";
const NOT_FOUND_TRIGGER: &str = r##"{"dialog-close":"#item-remove-dialog","watchlist-item-removed":{}}"##;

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

tpl!(MoveOptions<'a>, "item-move-options.html", query: &'a str, selected_id: Option<i64>, destinations: &'a [Destination]);
tpl!(MoveError<'a>, "item-move-error.html", message: &'a str);
tpl!(ItemRemoveFormFragment<'a>, "item-remove-form.html", form: &'a ItemRemoveForm);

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

pub(super) const fn parent_label(media_type: MediaType) -> &'static str {
    match media_type {
        MediaType::Episode => "Move show",
        MediaType::Comic => "Move volume",
        _ => "Move group",
    }
}

pub(crate) async fn move_form<const PARENT: bool>(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    Query(query): Query<MoveQuery>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let item = match lists.item(watchlist_id, item_id).await {
        Ok(Some(item)) => item,
        Ok(None) => return move_error(format, StatusCode::NOT_FOUND, "not_found", ITEM_NOT_FOUND_MESSAGE),
        Err(failure) => return move_internal(format, &failure),
    };
    if PARENT && item.parent_id.as_deref().is_none_or(str::is_empty) {
        return move_error(
            format,
            StatusCode::BAD_REQUEST,
            "validation_error",
            "Parent movement is unavailable for this item.",
        );
    }
    let summaries = match lists.counted_records_for_move(watchlist_id, &query.q.trim().to_lowercase()).await {
        Ok(summaries) => summaries,
        Err(failure) => return move_internal(format, &failure),
    };
    let destinations: Vec<_> = summaries
        .into_iter()
        .map(|summary| Destination {
            id: summary.watchlist.id,
            name: summary.watchlist.name,
            total_items: summary.total_items,
            custom: summary.watchlist.item_order_mode == ItemOrderMode::Custom,
        })
        .collect();
    if headers.get("hx-target").is_some_and(|value| value == "item-move-options-wrap") {
        return vary_response(
            format,
            render_move(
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
        ("move-parent", parent_label(item.media_type), "Select a watchlist to move this group to.")
    } else {
        ("move", "Move to another watchlist", "Select a watchlist to move this item to.")
    };
    let form = MoveForm {
        action: format!("/watchlists/{watchlist_id}/items/{item_id}/{operation}"),
        title,
        description,
        item_title: item.title,
        media: item.media_type.as_str(),
        poster: poster_url(item.poster_path.as_deref().unwrap_or_default(), "https://image.tmdb.org/t/p/w92/"),
        destinations,
        query: query.q,
        selected_id: query.destination_watchlist_id,
    };
    vary_response(
        format,
        match format.representation() {
            Representation::Json => Json(form).into_response(),
            _ => render_move(format, StatusCode::OK, form),
        },
    )
}

pub(crate) async fn move_submit<const PARENT: bool>(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(fields): FormOrJson<MoveFields>,
) -> Response {
    let position = match fields.position.as_deref().map(InsertionPosition::parse) {
        Some(None) => {
            return move_error(format, StatusCode::BAD_REQUEST, "validation_error", "Invalid insertion position.");
        }
        Some(Some(pos)) => Some(pos),
        None => None,
    };
    let insertion = match InsertionIntent::from_parts(position, fields.reference_item_id) {
        Ok(insertion) => insertion,
        Err(message) => return move_error(format, StatusCode::BAD_REQUEST, "invalid_reference", message),
    };
    let source = if PARENT {
        MoveSource::ParentFromItem { watchlist_id, item_id }
    } else {
        MoveSource::Item { watchlist_id: Some(watchlist_id), item_id }
    };
    let result = lists.move_items(source, fields.destination_watchlist_id, insertion).await;
    if !result.success() {
        let status = match result.code() {
            "internal_error" => StatusCode::INTERNAL_SERVER_ERROR,
            "not_found" => StatusCode::NOT_FOUND,
            "duplicate" => StatusCode::CONFLICT,
            _ => StatusCode::BAD_REQUEST,
        };
        if is_htmx_request(&headers) {
            return vary_response(
                format,
                render_move(
                    format,
                    if status.is_server_error() { status } else { StatusCode::OK },
                    MoveError { message: &result.message() },
                ),
            );
        }
        return move_error(format, status, result.code(), &result.message());
    }
    let outcome = json!({
        "success": true, "code": result.code(), "message": result.message(), "watchlistId": watchlist_id,
        "watchlistItemId": item_id, "destinationWatchlistId": fields.destination_watchlist_id, "affectedCount": result.affected_count(),
    });
    let response = if is_htmx_request(&headers) {
        let event = json!({ "watchlist-item-moved": outcome, "dialog-close": "#item-move-dialog" }).to_string();
        htmx_notice_response(Some(&event), &result.message())
    } else if format.representation() == Representation::Json {
        Json(outcome).into_response()
    } else {
        see_other_owned(format!("/watchlists/{watchlist_id}"))
    };
    vary_response(format, response)
}

fn render_move(format: ResponseFormat, status: StatusCode, template: impl Template) -> Response {
    match template.render() {
        Ok(markup) => (status, Html(markup)).into_response(),
        Err(failure) => move_internal(format, &failure),
    }
}
fn move_internal(format: ResponseFormat, failure: &impl std::fmt::Display) -> Response {
    eprintln!("Watchlist move request failed: {failure}");
    move_error(
        format,
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal_error",
        "Unable to move watchlist items. Please try again.",
    )
}
fn move_error(format: ResponseFormat, status: StatusCode, code: &str, message: &str) -> Response {
    vary_response(
        format,
        match format.representation() {
            Representation::Json => {
                (status, Json(json!({ "success": false, "code": code, "message": message }))).into_response()
            }
            _ => (status, message.to_owned()).into_response(),
        },
    )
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
    let mut body = json!({ "success": false, "code": code, "message": message, "watchlistId": watchlist_id });
    if let Some(id) = target.0 {
        body["watchlistItemId"] = json!(id);
    }
    if let Some(id) = target.1 {
        body["parentId"] = json!(id);
    }
    htmx_oob_error(
        client,
        status,
        body,
        "item-remove-error",
        "data-item-remove-error",
        message,
        (status == StatusCode::NOT_FOUND).then_some(NOT_FOUND_TRIGGER),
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
    (watchlist_id, item_id): (i64, i64),
    parent_id: Option<&str>,
    removed_count: u64,
    message: &str,
) -> Response {
    if client.htmx {
        let mut event = json!({ "watchlistId": watchlist_id, "watchlistItemId": item_id, "removedCount": removed_count, "message": message });
        if let Some(id) = parent_id {
            event["parentId"] = json!(id);
        }
        let trigger = json!({ "watchlist-item-removed": event, "dialog-close": "#item-remove-dialog" }).to_string();
        return htmx_notice_response(Some(&trigger), message);
    }
    if client.is_html() {
        return with_api_vary(see_other_owned(format!("/watchlists/{watchlist_id}")));
    }
    let mut body: Value = json!({ "success": true, "code": "removed", "message": message, "watchlistId": watchlist_id, "removedCount": removed_count });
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
            item_error(client, StatusCode::INTERNAL_SERVER_ERROR, "internal_error", error_message, ids)
        })?
        .ok_or_else(|| item_error(client, StatusCode::NOT_FOUND, "not_found", ITEM_NOT_FOUND_MESSAGE, ids))
}
fn render_remove(form: &ItemRemoveForm) -> Response {
    render_template(StatusCode::OK, ItemRemoveFormFragment { form }, "Unable to load removal dialog.")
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
                "watchlistId": item.watchlist_id, "watchlistItemId": item.id, "title": item.title, "label": RemovalLabels::for_media_type(item.media_type).item,
            }),
        ));
    }
    Ok(render_remove(&ItemRemoveForm::for_item(&item)))
}
pub async fn remove_parent_form(
    State(lists): State<Watchlists>,
    Path(ids): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Result<Response, Response> {
    let client = WebClient::from(&headers, format);
    let item = load_item(&lists, ids, client, PARENT_REMOVE_FAILED_MESSAGE).await?;
    let parent_id = item.parent_id.as_deref().filter(|id| !id.is_empty()).ok_or_else(|| {
        item_error(client, StatusCode::BAD_REQUEST, "validation_error", PARENT_UNAVAILABLE_MESSAGE, ids)
    })?;
    let parent_title = item.parent_title.as_deref().filter(|title| !title.is_empty()).unwrap_or(&item.title);
    let preview = lists
        .parent_removal_preview(ids.0, parent_id)
        .await
        .inspect_err(|error| eprintln!("Parent removal preview failed for {}/{parent_id}: {error}", ids.0))
        .ok()
        .flatten();
    if client.is_json() {
        return Ok(json_response(
            StatusCode::OK,
            json!({
                "watchlistId": item.watchlist_id, "watchlistItemId": item.id, "parentId": parent_id, "parentTitle": parent_title,
                "label": RemovalLabels::for_media_type(item.media_type).parent,
                "count": preview.map(|value| value.count), "watchedCount": preview.map(|value| value.watched_count),
            }),
        ));
    }
    Ok(render_remove(&ItemRemoveForm::for_parent(&item, parent_id, parent_title, preview)))
}
pub async fn remove_item_submit(
    State(lists): State<Watchlists>,
    Path(ids): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Result<Response, Response> {
    let client = WebClient::from(&headers, format);
    let result = lists.remove_item(ids.0, ids.1).await.map_err(|error| {
        eprintln!("Watchlist item removal failed for {}/{}: {error}", ids.0, ids.1);
        item_error(client, StatusCode::INTERNAL_SERVER_ERROR, "internal_error", ITEM_REMOVE_FAILED_MESSAGE, ids)
    })?;
    Ok(removed_response(client, ids, None, result.removed_count, RemovalResult::item_message()))
}
pub async fn remove_parent_submit(
    State(lists): State<Watchlists>,
    Path(ids): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(fields): FormOrJson<RemoveParentFields>,
) -> Result<Response, Response> {
    let client = WebClient::from(&headers, format);
    let parent_id = fields.parent_id.filter(|id| !id.is_empty()).ok_or_else(|| {
        item_error(client, StatusCode::BAD_REQUEST, "validation_error", PARENT_UNAVAILABLE_MESSAGE, ids)
    })?;
    let result = lists.remove_parent(ids.0, &parent_id).await.map_err(|error| {
        eprintln!("Watchlist parent removal failed for {}/{parent_id}: {error}", ids.0);
        remove_error(
            client,
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            PARENT_REMOVE_FAILED_MESSAGE,
            ids.0,
            (None, Some(&parent_id)),
        )
    })?;
    Ok(removed_response(client, ids, Some(&parent_id), result.removed_count, &result.parent_message()))
}
