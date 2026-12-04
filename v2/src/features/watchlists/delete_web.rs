use super::{DeleteOutcome, Watchlists};
use crate::http::{
    FormOrJson, Representation, ResponseFormat, is_htmx_request, see_other, with_api_vary,
};
use askama::Template;
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

const DELETED_MESSAGE: &str = "Watchlist deleted.";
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
    surface: &'static str,
    lineup_id: String,
}

#[derive(Template)]
#[template(path = "watchlist-delete-form.html")]
struct DeleteFormFragment<'a> {
    form: &'a DeleteWatchlistForm,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeleteDialogJson<'a> {
    watchlist_id: i64,
    name: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeletedJson {
    success: bool,
    code: &'static str,
    message: &'static str,
    watchlist_id: i64,
}

#[derive(Serialize)]
struct ErrorJson {
    success: bool,
    code: &'static str,
    message: &'static str,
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

    fn failure(&self, status: StatusCode, code: &'static str, message: &'static str) -> Response {
        if self.is_json() {
            return json_response(
                status,
                ErrorJson {
                    success: false,
                    code,
                    message,
                },
            );
        }
        let mut response = (status, message).into_response();
        if let Ok(value) = HeaderValue::from_str(message) {
            response
                .headers_mut()
                .insert(HeaderName::from_static("x-janus-message"), value);
        }
        with_api_vary(response)
    }

    fn deleted(&self, watchlist_id: i64, fields: &DeleteFields) -> Response {
        if self.htmx {
            return htmx_deleted(fields.surface.as_str());
        }
        if self.format.representation() == Representation::Html {
            return with_api_vary(see_other("/v2/watchlists"));
        }
        json_response(
            StatusCode::OK,
            DeletedJson {
                success: true,
                code: "deleted",
                message: DELETED_MESSAGE,
                watchlist_id,
            },
        )
    }
}

pub(crate) async fn delete_watchlist_form(
    State(lists): State<Watchlists>,
    Path(watchlist_id): Path<i64>,
    Query(fields): Query<DeleteFields>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let client = Client::from(&headers, format);
    let record = match lists.record(watchlist_id).await {
        Ok(Some(record)) => record,
        Ok(None) => {
            return client.failure(StatusCode::NOT_FOUND, "not_found", NOT_FOUND_MESSAGE);
        }
        Err(error) => {
            eprintln!("Delete dialog read failed for watchlist {watchlist_id}: {error}");
            return client.failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                FAILED_MESSAGE,
            );
        }
    };
    if client.is_json() {
        return json_response(
            StatusCode::OK,
            DeleteDialogJson {
                watchlist_id: record.id,
                name: &record.name,
            },
        );
    }
    render_form(&DeleteWatchlistForm {
        action: format!("/v2/watchlists/{watchlist_id}/delete"),
        name: record.name,
        surface: surface_value(&fields.surface),
        lineup_id: fields.lineup_id,
    })
}

pub(crate) async fn delete_watchlist_submit(
    State(lists): State<Watchlists>,
    Path(watchlist_id): Path<i64>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(fields): FormOrJson<DeleteFields>,
) -> Response {
    let client = Client::from(&headers, format);
    match lists.delete_watchlist(watchlist_id).await {
        Ok(DeleteOutcome::Deleted) => client.deleted(watchlist_id, &fields),
        Ok(DeleteOutcome::NotFound) => {
            client.failure(StatusCode::NOT_FOUND, "not_found", NOT_FOUND_MESSAGE)
        }
        Err(error) => {
            eprintln!("Delete failed for watchlist {watchlist_id}: {error}");
            client.failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                FAILED_MESSAGE,
            )
        }
    }
}

fn surface_value(raw: &str) -> &'static str {
    match raw {
        "detail" => "detail",
        "watch-now" => "watch-now",
        "lineup" => "lineup",
        _ => "home",
    }
}

fn htmx_deleted(surface: &str) -> Response {
    if surface == "detail" {
        let mut response = StatusCode::OK.into_response();
        response.headers_mut().insert(
            HeaderName::from_static("hx-redirect"),
            HeaderValue::from_static("/v2/watchlists"),
        );
        return with_api_vary(response);
    }
    let trigger = if surface_value(surface) == "home" {
        format!(
            r#"{{"watchlist-deleted":{{"message":"{DELETED_NOTICE}"}},"watchlist-saved":{{"message":"{DELETED_NOTICE}"}}}}"#
        )
    } else {
        format!(r#"{{"watchlist-deleted":{{"message":"{DELETED_NOTICE}"}}}}"#)
    };
    let mut response = StatusCode::NO_CONTENT.into_response();
    if let Ok(value) = HeaderValue::from_str(&trigger) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("hx-trigger"), value);
    }
    with_api_vary(response)
}

fn json_response(status: StatusCode, body: impl Serialize) -> Response {
    with_api_vary((status, Json(body)).into_response())
}

fn render_form(form: &DeleteWatchlistForm) -> Response {
    match (DeleteFormFragment { form }).render() {
        Ok(html) => with_api_vary((StatusCode::OK, Html(html)).into_response()),
        Err(error) => {
            eprintln!("Delete dialog render failed: {error}");
            with_api_vary(
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Unable to load delete dialog.",
                )
                    .into_response(),
            )
        }
    }
}
