use crate::features::watchlists::remove::ItemRemoveForm;
use crate::http::{
    Representation, ResponseFormat, is_htmx_request, see_other_owned, with_api_vary,
};
use askama::Template;
use axum::{
    Json,
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

#[derive(Template)]
#[template(path = "item-remove-form.html")]
struct ItemRemoveFormFragment<'a> {
    form: &'a ItemRemoveForm,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RemoveParentFields {
    pub(super) parent_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ErrorJson<'a> {
    pub(super) success: bool,
    pub(super) code: &'static str,
    pub(super) message: &'static str,
    pub(super) watchlist_id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) watchlist_item_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) parent_id: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ItemDialogJson<'a> {
    pub(super) watchlist_id: i64,
    pub(super) watchlist_item_id: i64,
    pub(super) title: &'a str,
    pub(super) label: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ParentDialogJson<'a> {
    pub(super) watchlist_id: i64,
    pub(super) watchlist_item_id: i64,
    pub(super) parent_id: &'a str,
    pub(super) parent_title: &'a str,
    pub(super) label: &'static str,
    pub(super) count: Option<u64>,
    pub(super) watched_count: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RemovedEvent<'a> {
    pub(super) watchlist_id: i64,
    pub(super) watchlist_item_id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) parent_id: Option<&'a str>,
    pub(super) removed_count: u64,
    pub(super) message: &'a str,
}

#[derive(Serialize)]
struct RemovedTrigger<'a> {
    #[serde(rename = "watchlist-item-removed")]
    event: RemovedEvent<'a>,
    #[serde(rename = "dialog-close")]
    dialog_close: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RemovedJson<'a> {
    pub(super) success: bool,
    pub(super) code: &'static str,
    pub(super) message: &'a str,
    pub(super) watchlist_id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) watchlist_item_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) parent_id: Option<&'a str>,
    pub(super) removed_count: u64,
}

pub(super) struct Client {
    htmx: bool,
    format: ResponseFormat,
}

impl Client {
    pub(super) fn from(headers: &HeaderMap, format: ResponseFormat) -> Self {
        Self {
            htmx: is_htmx_request(headers),
            format,
        }
    }

    pub(super) fn is_json(&self) -> bool {
        !self.htmx && self.format.representation() == Representation::Json
    }

    pub(super) fn error(&self, status: StatusCode, body: ErrorJson<'_>) -> Response {
        if self.is_json() {
            return json_response(status, body);
        }
        let mut response = if self.htmx {
            let html = format!(
                r#"<p id="item-remove-error" class="form-error" role="alert" data-item-remove-error hx-swap-oob="outerHTML">{}</p>"#,
                body.message
            );
            let mut res = (status, Html(html)).into_response();
            res.headers_mut().insert(
                HeaderName::from_static("hx-reswap"),
                HeaderValue::from_static("none"),
            );
            if status == StatusCode::NOT_FOUND {
                res.headers_mut().insert(
                    HeaderName::from_static("hx-trigger"),
                    HeaderValue::from_static(
                        r##"{"dialog-close":"#item-remove-dialog","watchlist-item-removed":{}}"##,
                    ),
                );
            }
            res
        } else {
            (status, body.message).into_response()
        };
        if let Ok(value) = HeaderValue::from_str(body.message) {
            response
                .headers_mut()
                .insert(HeaderName::from_static("x-janus-message"), value);
        }
        with_api_vary(response)
    }

    pub(super) fn item_error(
        &self,
        status: StatusCode,
        code: &'static str,
        message: &'static str,
        watchlist_id: i64,
        item_id: i64,
    ) -> Response {
        self.error(
            status,
            ErrorJson {
                success: false,
                code,
                message,
                watchlist_id,
                watchlist_item_id: Some(item_id),
                parent_id: None,
            },
        )
    }

    pub(super) fn removed(&self, event: RemovedEvent<'_>, json_body: RemovedJson<'_>) -> Response {
        if self.htmx {
            let message = event.message;
            let trigger = serde_json::to_string(&RemovedTrigger {
                event,
                dialog_close: "#item-remove-dialog",
            })
            .ok();
            return crate::http::htmx_notice_response(trigger.as_deref(), message);
        }
        if self.format.representation() == Representation::Html {
            return with_api_vary(see_other_owned(format!(
                "/watchlists/{}",
                event.watchlist_id
            )));
        }
        json_response(StatusCode::OK, json_body)
    }
}

pub(super) fn json_response(status: StatusCode, body: impl Serialize) -> Response {
    with_api_vary((status, Json(body)).into_response())
}

pub(super) fn render_form(form: &ItemRemoveForm) -> Response {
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
