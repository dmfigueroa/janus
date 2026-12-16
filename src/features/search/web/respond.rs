use crate::AppState;
use crate::features::watchlists::addition::WatchlistWriteResult;
use crate::http::{Representation, ResponseFormat};
use askama::Template;
use axum::{
    Json,
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use form_urlencoded::{Serializer, parse};
use serde_json::json;

#[derive(Template)]
#[template(path = "search-add-alert.html")]
struct SearchAlert<'a> {
    message: &'a str,
}

pub(super) struct ScopedContextOob {
    pub(super) id: i64,
    pub(super) name: String,
    pub(super) clear_href: String,
    pub(super) clear_get: String,
    pub(super) replace_url: String,
}

#[derive(Template)]
#[template(path = "search-saved-oob.html")]
struct SearchSavedOob<'a> {
    watchlist_id: i64,
    scoped_context: Option<&'a ScopedContextOob>,
}

pub(super) async fn resolve_scoped_context(
    state: &AppState,
    headers: &HeaderMap,
    watchlist_id: i64,
) -> Option<ScopedContextOob> {
    let raw_url = headers.get("hx-current-url")?.to_str().ok()?;
    let (path, query) = split_path_and_query(raw_url)?;
    if path != "/search" {
        return None;
    }
    let pairs: Vec<(String, String)> = parse(query.as_bytes())
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    let current_watchlist = pairs
        .iter()
        .find(|(key, _)| key == "watchlist")
        .and_then(|(_, value)| value.parse::<i64>().ok())?;
    if current_watchlist == watchlist_id {
        return None;
    }
    let record = state.lists.record(watchlist_id).await.ok()??;
    let mut replaced = Serializer::new(String::new());
    let mut clear_href_query = Serializer::new(String::new());
    let mut media_type = "movie".to_owned();
    for (key, value) in &pairs {
        if key == "watchlist" {
            replaced.append_pair("watchlist", &watchlist_id.to_string());
        } else {
            replaced.append_pair(key, value);
            if key == "type" && !value.is_empty() {
                media_type.clone_from(value);
            }
            if key != "page" {
                clear_href_query.append_pair(key, value);
            }
        }
    }
    clear_href_query.append_pair("page", "1");
    let mut clear_get_query = Serializer::new(String::new());
    clear_get_query.append_pair("type", &media_type);
    clear_get_query.append_pair("page", "1");
    Some(ScopedContextOob {
        id: watchlist_id,
        name: record.name,
        clear_href: format!("/search?{}", clear_href_query.finish()),
        clear_get: format!("/search?{}", clear_get_query.finish()),
        replace_url: format!("/search?{}", replaced.finish()),
    })
}

fn split_path_and_query(raw_url: &str) -> Option<(&str, &str)> {
    let after_scheme = raw_url
        .split_once("://")
        .map(|(_, rest)| rest.find('/').map_or("", |index| &rest[index..]))
        .unwrap_or(raw_url);
    let without_fragment = after_scheme.split('#').next().unwrap_or(after_scheme);
    without_fragment.split_once('?')
}

pub(super) fn add_response(
    format: ResponseFormat,
    result: &WatchlistWriteResult,
    quick_add: bool,
    watchlist_id: i64,
    scoped_context: Option<&ScopedContextOob>,
) -> Response {
    let body = json!({
        "success": result.success(),
        "code": result.code(),
        "message": result.message(),
        "affectedCount": result.affected_count(),
    });
    if format.representation() == Representation::Json {
        return vary(format, (json_status(result), Json(body)).into_response());
    }
    if result.success() {
        return vary(
            format,
            saved(result.message(), watchlist_id, scoped_context),
        );
    }
    if quick_add {
        return vary(
            format,
            crate::http::htmx_notice_response(None, result.message()),
        );
    }
    match (SearchAlert {
        message: result.message(),
    })
    .render()
    {
        Ok(markup) => vary(format, Html(markup).into_response()),
        Err(error) => {
            eprintln!("Search alert render failed: {error}");
            vary(
                format,
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Unable to render search.",
                )
                    .into_response(),
            )
        }
    }
}

pub(super) fn custom_saved_response(
    message: &str,
    watchlist_id: i64,
    scoped_context: Option<&ScopedContextOob>,
) -> Response {
    let trigger = json!({
        "dialog-close": "#custom-item-dialog",
        "custom-item-created": {},
        "search-added": {"message": message}
    })
    .to_string();
    saved_with_oob(&trigger, message, watchlist_id, scoped_context)
}

fn json_status(result: &WatchlistWriteResult) -> StatusCode {
    if result.success() {
        return StatusCode::OK;
    }
    match result.code() {
        "not_found" => StatusCode::NOT_FOUND,
        "provider_unavailable" | "provider_not_configured" => StatusCode::SERVICE_UNAVAILABLE,
        "internal_error" => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::BAD_REQUEST,
    }
}

fn saved(message: &str, watchlist_id: i64, scoped_context: Option<&ScopedContextOob>) -> Response {
    let trigger = json!({
        "dialog-close": "#search-dialog",
        "search-added": {"message": message}
    })
    .to_string();
    saved_with_oob(&trigger, message, watchlist_id, scoped_context)
}

fn saved_with_oob(
    trigger: &str,
    message: &str,
    watchlist_id: i64,
    scoped_context: Option<&ScopedContextOob>,
) -> Response {
    let notice = match crate::http::render_notification_oob(message, None) {
        Ok(html) => html,
        Err(error) => {
            eprintln!("Notification render failed: {error}");
            return crate::http::with_api_vary(
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Unable to render notification.",
                )
                    .into_response(),
            );
        }
    };
    let oob = match (SearchSavedOob {
        watchlist_id,
        scoped_context,
    })
    .render()
    {
        Ok(html) => html,
        Err(error) => {
            eprintln!("Search OOB render failed: {error}");
            return crate::http::htmx_notice_response(Some(trigger), message);
        }
    };
    let mut response = (StatusCode::OK, Html(format!("{notice}{oob}"))).into_response();
    response.headers_mut().insert(
        HeaderName::from_static("hx-reswap"),
        HeaderValue::from_static("none"),
    );
    if let Ok(value) = HeaderValue::from_str(&ascii_json(trigger)) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("hx-trigger"), value);
    }
    if let Some(scoped) = scoped_context
        && let Ok(value) = HeaderValue::from_str(&scoped.replace_url)
    {
        response
            .headers_mut()
            .insert(HeaderName::from_static("hx-replace-url"), value);
    }
    crate::http::with_api_vary(response)
}

fn ascii_json(json: &str) -> String {
    use std::fmt::Write as _;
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

pub(super) fn render_open_dialog(
    format: ResponseFormat,
    template: impl Template,
    dialog_selector: &str,
) -> Response {
    let mut response = render(format, template);
    if response.status() == StatusCode::OK {
        let trigger = json!({ "dialog-open": dialog_selector }).to_string();
        if let Ok(value) = HeaderValue::from_str(&ascii_json(&trigger)) {
            response
                .headers_mut()
                .insert(HeaderName::from_static("hx-trigger-after-swap"), value);
        }
    }
    response
}

pub(super) fn render_status(
    format: ResponseFormat,
    status: StatusCode,
    template: impl Template,
) -> Response {
    match template.render() {
        Ok(markup) => vary(format, (status, Html(markup)).into_response()),
        Err(error) => {
            eprintln!("Search render failed: {error}");
            vary(
                format,
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Unable to render search.",
                )
                    .into_response(),
            )
        }
    }
}

pub(super) fn render(format: ResponseFormat, template: impl Template) -> Response {
    match template.render() {
        Ok(markup) => vary(format, Html(markup).into_response()),
        Err(error) => {
            eprintln!("Search render failed: {error}");
            vary(
                format,
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Unable to render search.",
                )
                    .into_response(),
            )
        }
    }
}

pub(super) fn vary(format: ResponseFormat, mut response: Response) -> Response {
    if let Ok(value) = HeaderValue::from_str(format.vary()) {
        response.headers_mut().insert(header::VARY, value);
    }
    response
}
