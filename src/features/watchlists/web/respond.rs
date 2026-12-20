use crate::http::{Representation, ResponseFormat, is_htmx_request, with_api_vary};
use askama::Template;
use axum::{
    Json,
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use serde_json::Value;

#[derive(Clone, Copy)]
pub(crate) struct WebClient {
    pub(crate) htmx: bool,
    pub(crate) format: ResponseFormat,
}

impl WebClient {
    pub(crate) fn from(headers: &HeaderMap, format: ResponseFormat) -> Self {
        Self {
            htmx: is_htmx_request(headers),
            format,
        }
    }

    pub(crate) fn is_json(self) -> bool {
        !self.htmx && self.format.representation() == Representation::Json
    }

    pub(crate) fn is_html(self) -> bool {
        self.format.representation() == Representation::Html
    }
}

pub(crate) fn is_json_content_type(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("application/json"))
}

pub(crate) fn json_response(status: StatusCode, body: Value) -> Response {
    with_api_vary((status, Json(body)).into_response())
}

pub(crate) fn render_template(
    status: StatusCode,
    template: impl Template,
    fallback_error: &'static str,
) -> Response {
    match template.render() {
        Ok(html) => with_api_vary((status, Html(html)).into_response()),
        Err(error) => {
            eprintln!("Watchlist template render failed: {error}");
            with_api_vary((StatusCode::INTERNAL_SERVER_ERROR, fallback_error).into_response())
        }
    }
}

pub(crate) fn htmx_oob_error(
    client: WebClient,
    status: StatusCode,
    json_body: Value,
    element_id: &str,
    data_attr: &str,
    message: &str,
    trigger: Option<&str>,
) -> Response {
    if client.is_json() {
        return json_response(status, json_body);
    }
    let mut response = if client.htmx {
        let html = format!(
            r#"<p id="{element_id}" class="form-error" role="alert" {data_attr} hx-swap-oob="outerHTML">{message}</p>"#
        );
        let mut res = (status, Html(html)).into_response();
        res.headers_mut().insert(
            HeaderName::from_static("hx-reswap"),
            HeaderValue::from_static("none"),
        );
        if let Some(trigger) = trigger
            && let Ok(value) = HeaderValue::from_str(trigger)
        {
            res.headers_mut()
                .insert(HeaderName::from_static("hx-trigger"), value);
        }
        res
    } else {
        (status, message.to_owned()).into_response()
    };
    if let Ok(value) = HeaderValue::from_str(message) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("x-janus-message"), value);
    }
    with_api_vary(response)
}
