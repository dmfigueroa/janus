use crate::AppState;
use crate::features::watchlists::addition::WatchlistWriteResult;
use crate::http::{
    Representation, ResponseFormat, ascii_json, htmx_notice_response, render_notification_oob,
    render_template, tpl, vary_response, with_api_vary,
};
use askama::Template;
use axum::{
    Json,
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
};
use form_urlencoded::{Serializer, parse};
use serde_json::json;

tpl!(SearchAlert<'a>, "search-add-alert.html", message: &'a str);
tpl!(SearchSavedOob<'a>, "search-saved-oob.html", watchlist_id: i64, scoped_context: Option<&'a ScopedContextOob>);

pub(super) struct ScopedContextOob {
    pub(super) id: i64,
    pub(super) name: String,
    pub(super) clear_href: String,
    pub(super) clear_get: String,
    pub(super) replace_url: String,
}

pub(super) async fn resolve_scoped_context(
    state: &AppState,
    headers: &HeaderMap,
    watchlist_id: i64,
) -> Option<ScopedContextOob> {
    let raw_url = headers.get("hx-current-url")?.to_str().ok()?;
    let without_scheme = raw_url.split_once("://").map_or(raw_url, |(_, rest)| {
        rest.find('/').map_or("", |i| &rest[i..])
    });
    let (path, query) = without_scheme.split('#').next()?.split_once('?')?;
    if path != "/search" {
        return None;
    }
    let pairs: Vec<(String, String)> = parse(query.as_bytes())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if pairs
        .iter()
        .find(|(k, _)| k == "watchlist")?
        .1
        .parse::<i64>()
        .ok()?
        == watchlist_id
    {
        return None;
    }
    let record = state.lists.record(watchlist_id).await.ok()??;
    let (mut replaced, mut clear_href, mut media_type) = (
        Serializer::new(String::new()),
        Serializer::new(String::new()),
        "movie".to_owned(),
    );
    for (key, value) in &pairs {
        if key == "watchlist" {
            replaced.append_pair("watchlist", &watchlist_id.to_string());
        } else {
            replaced.append_pair(key, value);
            if key == "type" && !value.is_empty() {
                media_type.clone_from(value);
            }
            if key != "page" {
                clear_href.append_pair(key, value);
            }
        }
    }
    clear_href.append_pair("page", "1");
    let mut clear_get = Serializer::new(String::new());
    clear_get
        .append_pair("type", &media_type)
        .append_pair("page", "1");
    Some(ScopedContextOob {
        id: watchlist_id,
        name: record.name,
        clear_href: format!("/search?{}", clear_href.finish()),
        clear_get: format!("/search?{}", clear_get.finish()),
        replace_url: format!("/search?{}", replaced.finish()),
    })
}

pub(super) fn add_response(
    format: ResponseFormat,
    result: &WatchlistWriteResult,
    quick_add: bool,
    watchlist_id: i64,
    scoped: Option<&ScopedContextOob>,
) -> Response {
    if format.representation() == Representation::Json {
        let status = if result.success() {
            StatusCode::OK
        } else {
            match result.code() {
                "not_found" => StatusCode::NOT_FOUND,
                "provider_unavailable" | "provider_not_configured" => {
                    StatusCode::SERVICE_UNAVAILABLE
                }
                "internal_error" => StatusCode::INTERNAL_SERVER_ERROR,
                _ => StatusCode::BAD_REQUEST,
            }
        };
        return vary_response(format, (status, Json(json!({
            "success": result.success(), "code": result.code(), "message": result.message(), "affectedCount": result.affected_count(),
        }))).into_response());
    }
    if result.success() {
        let trigger = json!({"dialog-close": "#search-dialog", "search-added": {"message": result.message()}}).to_string();
        return vary_response(
            format,
            saved_with_oob(&trigger, result.message(), watchlist_id, scoped),
        );
    }
    if quick_add {
        return vary_response(format, htmx_notice_response(None, result.message()));
    }
    render(
        format,
        &SearchAlert {
            message: result.message(),
        },
    )
}

pub(super) fn custom_saved_response(
    message: &str,
    watchlist_id: i64,
    scoped: Option<&ScopedContextOob>,
) -> Response {
    let trigger = json!({"dialog-close": "#custom-item-dialog", "custom-item-created": {}, "search-added": {"message": message}}).to_string();
    saved_with_oob(&trigger, message, watchlist_id, scoped)
}

fn saved_with_oob(
    trigger: &str,
    message: &str,
    watchlist_id: i64,
    scoped_context: Option<&ScopedContextOob>,
) -> Response {
    let Ok(notice) = render_notification_oob(message, None) else {
        return with_api_vary(
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to render notification.",
            )
                .into_response(),
        );
    };
    let Ok(oob) = (SearchSavedOob {
        watchlist_id,
        scoped_context,
    })
    .render() else {
        return htmx_notice_response(Some(trigger), message);
    };
    let mut response = (StatusCode::OK, Html(format!("{notice}{oob}"))).into_response();
    response.headers_mut().insert(
        HeaderName::from_static("hx-reswap"),
        HeaderValue::from_static("none"),
    );
    if let Ok(v) = HeaderValue::from_str(&ascii_json(trigger)) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("hx-trigger"), v);
    }
    if let Some(s) = scoped_context
        && let Ok(v) = HeaderValue::from_str(&s.replace_url)
    {
        response
            .headers_mut()
            .insert(HeaderName::from_static("hx-replace-url"), v);
    }
    with_api_vary(response)
}

pub(super) fn render_open_dialog(
    format: ResponseFormat,
    template: &impl Template,
    selector: &str,
) -> Response {
    let mut response = render(format, template);
    if response.status() == StatusCode::OK
        && let Ok(v) =
            HeaderValue::from_str(&ascii_json(&json!({"dialog-open": selector}).to_string()))
    {
        response
            .headers_mut()
            .insert(HeaderName::from_static("hx-trigger-after-swap"), v);
    }
    response
}

pub(super) fn render_status(
    format: ResponseFormat,
    status: StatusCode,
    template: &impl Template,
) -> Response {
    vary_response(
        format,
        render_template(status, template, "Unable to render search."),
    )
}
pub(super) fn render(format: ResponseFormat, template: &impl Template) -> Response {
    render_status(format, StatusCode::OK, template)
}

pub(super) fn detail_json(view: &super::view::DetailView) -> serde_json::Value {
    json!({
        "provider": view.provider, "providerId": view.provider_id, "mediaType": view.media_type, "title": view.title,
        "posterImage": view.has_poster.then_some(&view.poster), "year": view.year_label,
        "releaseDate": (!view.release_date.is_empty()).then_some(&view.release_date), "overview": view.overview,
    })
}
