//! Shared browser/API transport policy. Feature handlers own their representations.
mod revalidation;

pub use revalidation::{
    UndoNotice, htmx_notice_response, render_notification_oob, revalidate_html,
};
pub(crate) use revalidation::{
    cached_response, compression_layer, if_none_match_matches, not_modified_with_vary,
    with_html_etag,
};

use askama::Template;
use axum::{
    Form, Json,
    extract::{FromRequest, FromRequestParts, Request},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header, request::Parts},
    response::{Html, IntoResponse, Response},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{convert::Infallible, fmt::Write as _, future::Future};

macro_rules! tpl {
    ($vis:vis $name:ident $(<$lt:lifetime>)?, $path:literal $(, $field:ident : $ty:ty)* $(,)?) => {
        #[derive(askama::Template)]
        #[template(path = $path)]
        $vis struct $name $(<$lt>)? { $($field: $ty,)* }
    };
}
pub(crate) use tpl;

macro_rules! str_enum {
    ($vis:vis enum $name:ident { $($variant:ident => $str:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        $vis enum $name { $($variant,)+ }
        impl $name {
            pub fn parse(value: &str) -> Option<Self> {
                match value { $($str => Some(Self::$variant),)+ _ => None }
            }
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $str,)+ }
            }
        }
    };
}
pub(crate) use str_enum;

pub struct FormOrJson<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for FormOrJson<T> {
    type Rejection = Response;
    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        if is_json_content_type(request.headers()) {
            Json::<T>::from_request(request, state)
                .await
                .map(|Json(v)| Self(v))
                .map_err(IntoResponse::into_response)
        } else {
            Form::<T>::from_request(request, state)
                .await
                .map(|Form(v)| Self(v))
                .map_err(IntoResponse::into_response)
        }
    }
}

pub const API_VARY: &str = "HX-Request, Accept";
const PAGE_VARY: &str = "HX-Request, HX-History-Restore-Request, Accept";

pub fn is_htmx_request(headers: &HeaderMap) -> bool {
    headers.get("hx-request").is_some_and(|v| v == "true")
}

pub(crate) fn is_json_content_type(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(';')
                .next()
                .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/json"))
        })
}

pub fn with_api_vary(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::VARY, HeaderValue::from_static(API_VARY));
    response
}

pub(crate) fn vary_response(format: ResponseFormat, mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::VARY, HeaderValue::from_static(format.vary()));
    response
}

pub fn with_hx_trigger(mut response: Response, payload: &impl Serialize) -> Response {
    if let Ok(serialized) = serde_json::to_string(payload) {
        set_header(&mut response, "hx-trigger", &ascii_json(&serialized));
    }
    response
}

pub fn htmx_trigger_no_content(payload: &impl Serialize) -> Response {
    with_api_vary(with_hx_trigger(
        StatusCode::NO_CONTENT.into_response(),
        payload,
    ))
}

pub(crate) fn ascii_json(json: &str) -> String {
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

pub fn see_other(location: &'static str) -> Response {
    with_api_vary(
        (
            StatusCode::SEE_OTHER,
            [(header::LOCATION, HeaderValue::from_static(location))],
        )
            .into_response(),
    )
}

pub fn see_other_owned(location: String) -> Response {
    let location =
        HeaderValue::from_str(&location).expect("redirect paths are valid header values");
    with_api_vary((StatusCode::SEE_OTHER, [(header::LOCATION, location)]).into_response())
}

pub(crate) fn render_template(
    status: StatusCode,
    template: &impl Template,
    fallback: &'static str,
) -> Response {
    match template.render() {
        Ok(html) => (status, Html(html)).into_response(),
        Err(error) => {
            eprintln!("Template render failed: {error}");
            (StatusCode::INTERNAL_SERVER_ERROR, fallback).into_response()
        }
    }
}

pub(crate) fn render_api_template(
    status: StatusCode,
    template: impl Template,
    fallback: &'static str,
) -> Response {
    with_api_vary(render_template(status, &template, fallback))
}

pub(crate) fn json_response(status: StatusCode, body: impl Serialize) -> Response {
    with_api_vary((status, Json(body)).into_response())
}

pub(crate) fn htmx_oob_error(
    client: WebClient,
    status: StatusCode,
    json_body: Value,
    id: &str,
    attr: &str,
    message: &str,
    trigger: Option<&str>,
) -> Response {
    if client.is_json() {
        return json_response(status, json_body);
    }
    let mut response = if client.htmx {
        let html = format!(
            r#"<p id="{id}" class="form-error" role="alert" {attr} hx-swap-oob="outerHTML">{message}</p>"#
        );
        let mut res = (status, Html(html)).into_response();
        set_header(&mut res, "hx-reswap", "none");
        if let Some(t) = trigger {
            set_header(&mut res, "hx-trigger", t);
        }
        res
    } else {
        (status, message.to_owned()).into_response()
    };
    set_header(&mut response, "x-janus-message", message);
    with_api_vary(response)
}

pub(crate) fn set_header(response: &mut Response, name: &'static str, value: &str) {
    if let Ok(header_value) = HeaderValue::from_str(value) {
        response
            .headers_mut()
            .insert(HeaderName::from_static(name), header_value);
    }
}

pub(crate) fn htmx_error_response(status: StatusCode, message: &str) -> Response {
    let mut response = (status, message.to_owned()).into_response();
    set_header(&mut response, "x-janus-message", message);
    with_api_vary(response)
}

pub(crate) fn parse_positive_id(raw: &str) -> Option<i64> {
    raw.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| raw.parse::<i64>().ok().filter(|&id| id > 0))
        .flatten()
}

pub(crate) fn parse_form_bool(value: &str) -> Option<bool> {
    match value {
        "true" | "1" | "on" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Representation {
    Page,
    Html,
    Json,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ResponseFormat {
    representation: Representation,
    vary: &'static str,
}

impl ResponseFormat {
    pub fn representation(self) -> Representation {
        self.representation
    }
    pub fn vary(self) -> &'static str {
        self.vary
    }
    pub async fn respond<T: Serialize, E>(
        self,
        json: T,
        html: impl Future<Output = Result<Html<String>, E>>,
    ) -> Result<Response, E> {
        let response = match self.representation {
            Representation::Page | Representation::Html => html.await?.into_response(),
            Representation::Json => Json(json).into_response(),
        };
        Ok(([(header::VARY, self.vary)], response).into_response())
    }
}

impl<S: Send + Sync> FromRequestParts<S> for ResponseFormat {
    type Rejection = Infallible;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(select_representation(&parts.method, &parts.headers))
    }
}

pub fn select_representation(method: &Method, headers: &HeaderMap) -> ResponseFormat {
    let enabled = |name: &str| headers.get(name).is_some_and(|v| v == "true");
    let accepts = |mime: &str| {
        headers
            .get(header::ACCEPT)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains(mime))
    };
    let navigation = method == Method::GET || method == Method::HEAD;
    let representation = if navigation {
        if enabled("hx-history-restore-request") {
            Representation::Page
        } else if enabled("hx-request") {
            Representation::Html
        } else if accepts("application/json") {
            Representation::Json
        } else {
            Representation::Page
        }
    } else if enabled("hx-request") || accepts("text/html") {
        Representation::Html
    } else {
        Representation::Json
    };
    ResponseFormat {
        representation,
        vary: if navigation { PAGE_VARY } else { API_VARY },
    }
}
