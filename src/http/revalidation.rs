use axum::{
    body::Body,
    extract::Request,
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use sha2::{Digest, Sha256};

const HTML_CACHE: &str = "no-cache";

pub async fn revalidate_html(request: Request, next: Next) -> Response {
    let revalidating = matches!(*request.method(), Method::GET | Method::HEAD);
    let if_none_match = request.headers().get(header::IF_NONE_MATCH).cloned();
    let response = next.run(request).await;
    let is_html = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/html"));
    if !revalidating
        || response.status() != StatusCode::OK
        || !is_html
        || response.headers().contains_key(header::ETAG)
    {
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
    let etag = format!("\"{:x}\"", Sha256::digest(&bytes));
    parts
        .headers
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(HTML_CACHE));
    parts.headers.insert(
        header::ETAG,
        HeaderValue::from_str(&etag).expect("quoted hash is a valid header value"),
    );
    parts.headers.remove(header::CONTENT_LENGTH);
    if if_none_match_matches(if_none_match.as_ref(), &etag) {
        parts.status = StatusCode::NOT_MODIFIED;
        return Response::from_parts(parts, Body::empty());
    }
    Response::from_parts(parts, Body::from(bytes))
}

pub(crate) fn cached_response(
    headers: &HeaderMap,
    body: &'static [u8],
    etag: &'static str,
    content_type: &'static str,
    cache_control: &'static str,
) -> Response {
    let mut response = if if_none_match_matches(headers.get(header::IF_NONE_MATCH), etag) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        Response::new(Body::from(body))
    };
    let response_headers = response.headers_mut();
    response_headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    response_headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control),
    );
    response_headers.insert(header::ETAG, HeaderValue::from_static(etag));
    response
}

pub(crate) fn compression_layer() -> tower_http::compression::CompressionLayer {
    tower_http::compression::CompressionLayer::new()
        .br(true)
        .gzip(true)
        .quality(tower_http::CompressionLevel::Fastest)
}

pub(crate) fn with_html_etag(mut response: Response, etag: &str) -> Response {
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(HTML_CACHE));
    headers.insert(
        header::ETAG,
        HeaderValue::from_str(etag).expect("quoted hash is a valid header value"),
    );
    response
}

pub(crate) fn not_modified_with_vary(etag: &str, vary: &'static str) -> Response {
    (
        StatusCode::NOT_MODIFIED,
        [
            (header::CACHE_CONTROL, HeaderValue::from_static(HTML_CACHE)),
            (
                header::ETAG,
                HeaderValue::from_str(etag).expect("quoted hash is a valid header value"),
            ),
            (header::VARY, HeaderValue::from_static(vary)),
        ],
    )
        .into_response()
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
                        .is_some_and(|stripped| stripped == etag)
            })
        })
}
