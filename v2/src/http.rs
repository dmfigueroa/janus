//! Shared browser/API transport policy. Feature handlers own their representations.
use askama::Template;
use axum::{
    Form, Json,
    extract::{FromRequest, FromRequestParts, Request},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header, request::Parts},
    middleware::Next,
    response::{Html, IntoResponse, Response},
};
use serde::{Serialize, de::DeserializeOwned};
use std::{convert::Infallible, fmt::Write as _, future::Future};

/// Delegate body decoding and rejection responses to Axum's native extractors.
pub struct FormOrJson<T>(pub T);

impl<S, T> FromRequest<S> for FormOrJson<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = Response;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        let json = request
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("application/json"));
        if json {
            Json::<T>::from_request(request, state)
                .await
                .map(|Json(value)| Self(value))
                .map_err(IntoResponse::into_response)
        } else {
            Form::<T>::from_request(request, state)
                .await
                .map(|Form(value)| Self(value))
                .map_err(IntoResponse::into_response)
        }
    }
}

/// Vary for API and mutation responses that switch on HTMX vs Accept.
pub const API_VARY: &str = "HX-Request, Accept";
const PAGE_VARY: &str = "HX-Request, HX-History-Restore-Request, Accept";

const HTML_CACHE: &str = "no-cache";

pub async fn revalidate_html(request: Request, next: Next) -> Response {
    let revalidating = matches!(*request.method(), Method::GET | Method::HEAD);
    let if_none_match = request.headers().get(header::IF_NONE_MATCH).cloned();
    let response = next.run(request).await;
    if !revalidating || response.status() != StatusCode::OK || !is_html(&response) {
        return response;
    }

    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, usize::MAX).await else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Unable to read HTML response",
        )
            .into_response();
    };
    let etag = content_etag(&bytes);
    parts
        .headers
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(HTML_CACHE));
    parts.headers.insert(
        header::ETAG,
        HeaderValue::from_str(&etag).expect("a quoted hash is a valid header value"),
    );
    parts.headers.remove(header::CONTENT_LENGTH);

    if if_none_match_matches(if_none_match.as_ref(), &etag) {
        parts.status = StatusCode::NOT_MODIFIED;
        return Response::from_parts(parts, axum::body::Body::empty());
    }
    Response::from_parts(parts, axum::body::Body::from(bytes))
}

/// Whether the request is an HTMX swap (`HX-Request: true`).
pub fn is_htmx_request(headers: &HeaderMap) -> bool {
    headers
        .get("hx-request")
        .is_some_and(|value| value == "true")
}

/// Attach the shared write/API Vary header.
pub fn with_api_vary(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::VARY, HeaderValue::from_static(API_VARY));
    response
}

/// Attach an ASCII-safe JSON `HX-Trigger` header so Unicode payloads stay valid header values.
pub fn with_hx_trigger(mut response: Response, payload: &impl Serialize) -> Response {
    if let Ok(serialized) = serde_json::to_string(payload)
        && let Ok(value) = HeaderValue::from_str(&ascii_json(&serialized))
    {
        response
            .headers_mut()
            .insert(HeaderName::from_static("hx-trigger"), value);
    }
    response
}

/// `204 No Content` HTMX trigger response with the shared write/API `Vary` header.
pub fn htmx_trigger_no_content(payload: &impl Serialize) -> Response {
    with_api_vary(with_hx_trigger(
        StatusCode::NO_CONTENT.into_response(),
        payload,
    ))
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

/// `303 See Other` redirect that still advertises HTMX/Accept negotiation.
pub fn see_other(location: &'static str) -> Response {
    with_api_vary(
        (
            StatusCode::SEE_OTHER,
            [(header::LOCATION, HeaderValue::from_static(location))],
        )
            .into_response(),
    )
}

/// Owned-location variant of [`see_other`].
pub fn see_other_owned(location: String) -> Response {
    let location =
        HeaderValue::from_str(&location).expect("watchlist redirect paths are valid header values");
    with_api_vary((StatusCode::SEE_OTHER, [(header::LOCATION, location)]).into_response())
}

fn is_html(response: &Response) -> bool {
    response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/html"))
}

pub(crate) fn content_etag(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("\"{:x}\"", Sha256::digest(bytes))
}

pub(crate) fn if_none_match_matches(value: Option<&HeaderValue>, etag: &str) -> bool {
    value
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value.split(',').map(str::trim).any(|candidate| {
                candidate == "*"
                    || candidate == etag
                    || candidate
                        .strip_prefix("W/")
                        .is_some_and(|candidate| candidate == etag)
            })
        })
}

/// The representation a handler should return.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Representation {
    /// Full document for ordinary browser navigation and history restoration.
    Page,
    /// HTML fragment for HTMX swaps.
    Html,
    Json,
}

/// The representation selected for a request and the inputs that selected it.
///
/// Feature handlers receive this instead of reading HTMX headers themselves, so
/// full-page, fragment and JSON responses share one selection and response path.
#[derive(Clone, Copy)]
pub struct ResponseFormat {
    representation: Representation,
    vary: &'static str,
}

impl ResponseFormat {
    /// The representation selected for this request.
    pub fn representation(self) -> Representation {
        self.representation
    }

    /// `Vary` values for the representation this request selected.
    pub fn vary(self) -> &'static str {
        self.vary
    }
}

/// Browser navigation defaults to a page and API calls default to JSON.
impl<S: Send + Sync> FromRequestParts<S> for ResponseFormat {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(select_representation(&parts.method, &parts.headers))
    }
}

pub fn select_representation(method: &Method, headers: &HeaderMap) -> ResponseFormat {
    let enabled = |name: &str| headers.get(name).is_some_and(|value| value == "true");
    let accepts = |media_type: &str| {
        headers
            .get(header::ACCEPT)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.contains(media_type))
    };
    // HTMX restores history with a GET, and Axum routes HEAD through the GET
    // handler, so both share navigation metadata. Mutations never enter browser
    // history and keep returning fragments or JSON for their existing callers.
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

impl ResponseFormat {
    /// Evaluate HTML rendering only when requested, preserving the cheaper API path.
    ///
    /// # Errors
    /// Returns the error produced by the HTML renderer. The JSON path never runs it.
    pub async fn respond<T, E>(
        self,
        json: T,
        html: impl Future<Output = Result<Html<String>, E>>,
    ) -> Result<Response, E>
    where
        T: Serialize,
    {
        let response = match self.representation {
            Representation::Page | Representation::Html => html.await?.into_response(),
            Representation::Json => Json(json).into_response(),
        };
        Ok(([(header::VARY, self.vary)], response).into_response())
    }
}

pub struct UndoNotice<'a> {
    pub href: &'a str,
    pub target: &'a str,
    pub surface: &'a str,
    pub lineup_id: &'a str,
    pub query: &'a str,
    pub cursor: &'a str,
    pub item_id: i64,
    pub action_name: &'a str,
    pub previous_position: &'a str,
    pub applied_position: &'a str,
}

struct Notice<'a> {
    message: &'a str,
    undo: Option<UndoNotice<'a>>,
}

#[derive(Template)]
#[template(path = "notification-oob.html")]
struct NoticeFragment<'a> {
    notice: &'a Notice<'a>,
}

pub fn render_notification_oob(
    message: &str,
    undo: Option<UndoNotice<'_>>,
) -> Result<String, askama::Error> {
    let notice = Notice { message, undo };
    NoticeFragment { notice: &notice }.render()
}

pub fn htmx_notice_response(trigger: Option<&str>, message: &str) -> Response {
    let html = match render_notification_oob(message, None) {
        Ok(html) => html,
        Err(error) => {
            eprintln!("Notification render failed: {error}");
            return with_api_vary(
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Unable to render notification.",
                )
                    .into_response(),
            );
        }
    };
    let mut response = (StatusCode::OK, Html(html)).into_response();
    response.headers_mut().insert(
        HeaderName::from_static("hx-reswap"),
        HeaderValue::from_static("none"),
    );
    if let Some(trigger_value) = trigger
        && let Ok(header_value) = HeaderValue::from_str(&ascii_json(trigger_value))
    {
        response
            .headers_mut()
            .insert(HeaderName::from_static("hx-trigger"), header_value);
    }
    with_api_vary(response)
}
