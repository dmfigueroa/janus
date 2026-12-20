use super::{DeleteOutcome, WatchlistSurface, Watchlists};
use crate::http::{FormOrJson, ResponseFormat, htmx_notice_response, see_other, with_api_vary};
use crate::http::{
    WebClient, htmx_oob_error, json_response, render_api_template as render_template,
};
use askama::Template;
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;

const DELETED_NOTICE: &str = "Watchlist deleted";
const NOT_FOUND_MESSAGE: &str = "Watchlist not found.";
const FAILED_MESSAGE: &str = "Failed to delete watchlist. Please try again.";

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct DeleteFields {
    surface: String,
    #[serde(rename = "lineupId")]
    lineup_id: String,
}

struct DeleteWatchlistForm {
    action: String,
    name: String,
    confirm_pattern: String,
    surface: WatchlistSurface,
    lineup_id: String,
}

#[derive(Template)]
#[template(path = "watchlist-delete-form.html")]
struct DeleteFormFragment<'a> {
    form: &'a DeleteWatchlistForm,
}

fn confirm_pattern(name: &str) -> String {
    let mut escaped = String::with_capacity(name.len() + 8);
    escaped.push_str(r"\s*");
    for ch in name.trim().chars() {
        if matches!(
            ch,
            '\\' | '^' | '$' | '.' | '|' | '?' | '*' | '+' | '(' | ')' | '[' | ']' | '{' | '}'
        ) {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped.push_str(r"\s*");
    escaped
}

fn failure(
    client: WebClient,
    status: StatusCode,
    code: &'static str,
    message: &'static str,
) -> Response {
    htmx_oob_error(
        client,
        status,
        json!({ "success": false, "code": code, "message": message }),
        "watchlist-delete-error",
        "data-watchlist-delete-error",
        message,
        None,
    )
}

pub(crate) async fn delete_watchlist_form(
    State(lists): State<Watchlists>,
    Path(watchlist_id): Path<i64>,
    Query(fields): Query<DeleteFields>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let client = WebClient::from(&headers, format);
    let record = match lists.record(watchlist_id).await {
        Ok(Some(record)) => record,
        Ok(None) => {
            return failure(
                client,
                StatusCode::NOT_FOUND,
                "not_found",
                NOT_FOUND_MESSAGE,
            );
        }
        Err(error) => {
            eprintln!("Delete dialog read failed for watchlist {watchlist_id}: {error}");
            return failure(
                client,
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                FAILED_MESSAGE,
            );
        }
    };
    if client.is_json() {
        return json_response(
            StatusCode::OK,
            json!({ "watchlistId": record.id, "name": record.name }),
        );
    }
    let pattern = confirm_pattern(&record.name);
    let form = DeleteWatchlistForm {
        action: format!("/watchlists/{watchlist_id}/delete"),
        name: record.name,
        confirm_pattern: pattern,
        surface: WatchlistSurface::from_delete(&fields.surface),
        lineup_id: fields.lineup_id,
    };
    render_template(
        StatusCode::OK,
        DeleteFormFragment { form: &form },
        "Unable to load delete dialog.",
    )
}

pub(crate) async fn delete_watchlist_submit(
    State(lists): State<Watchlists>,
    Path(watchlist_id): Path<i64>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(fields): FormOrJson<DeleteFields>,
) -> Response {
    let client = WebClient::from(&headers, format);
    match lists.delete_watchlist(watchlist_id).await {
        Ok(DeleteOutcome::Deleted) => {
            if client.htmx {
                let surface = WatchlistSurface::from_delete(&fields.surface);
                if surface == WatchlistSurface::Detail {
                    let mut response = StatusCode::OK.into_response();
                    response.headers_mut().insert(
                        HeaderName::from_static("hx-redirect"),
                        HeaderValue::from_static("/watchlists"),
                    );
                    return with_api_vary(response);
                }
                let trigger = if surface == WatchlistSurface::Home {
                    json!({ "watchlist-deleted": { "message": DELETED_NOTICE }, "watchlist-saved": { "message": DELETED_NOTICE }, "dialog-close": "#watchlist-delete-dialog" })
                } else {
                    json!({ "watchlist-deleted": { "message": DELETED_NOTICE }, "dialog-close": "#watchlist-delete-dialog" })
                };
                return htmx_notice_response(Some(&trigger.to_string()), DELETED_NOTICE);
            }
            if client.is_html() {
                return with_api_vary(see_other("/watchlists"));
            }
            json_response(
                StatusCode::OK,
                json!({ "success": true, "code": "deleted", "message": "Watchlist deleted.", "watchlistId": watchlist_id }),
            )
        }
        Ok(DeleteOutcome::NotFound) => failure(
            client,
            StatusCode::NOT_FOUND,
            "not_found",
            NOT_FOUND_MESSAGE,
        ),
        Err(error) => {
            eprintln!("Delete failed for watchlist {watchlist_id}: {error}");
            failure(
                client,
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                FAILED_MESSAGE,
            )
        }
    }
}
