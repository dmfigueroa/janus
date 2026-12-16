use axum::{
    extract::Request,
    http::{HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};

const HTML_CACHE: &str = "no-cache";

pub async fn revalidate_html(request: Request, next: Next) -> Response {
    let revalidating = matches!(*request.method(), Method::GET | Method::HEAD);
    let if_none_match = request.headers().get(header::IF_NONE_MATCH).cloned();
    let response = next.run(request).await;
    if !revalidating
        || response.status() != StatusCode::OK
        || !is_html(&response)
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

/// Negotiate Brotli or gzip compression per `Accept-Encoding` at the fastest
/// level so dynamic HTML gets >97% size reduction without high Brotli CPU latency.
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
        HeaderValue::from_str(etag).expect("a quoted hash is a valid header value"),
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
                HeaderValue::from_str(etag).expect("a quoted hash is a valid header value"),
            ),
            (header::VARY, HeaderValue::from_static(vary)),
        ],
    )
        .into_response()
}

fn is_html(response: &Response) -> bool {
    response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/html"))
}

fn content_etag(bytes: &[u8]) -> String {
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
