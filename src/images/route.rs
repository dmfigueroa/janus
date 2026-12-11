use super::allow::{self, ResolveHost, SystemLookup};
use super::codec::resize;
use super::fetch::{FetchPoster, ReqwestFetch};
use super::{ImgError, ThumbSize};
use axum::{
    Router,
    extract::{FromRequestParts, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;

const CACHE_CONTROL: &str = "public, max-age=86400, s-maxage=604800";

#[derive(Clone)]
pub struct ImageProxy<F, R> {
    fetch: F,
    resolve: R,
}

impl<F, R> ImageProxy<F, R> {
    pub fn new(fetch: F, resolve: R) -> Self {
        Self { fetch, resolve }
    }
}

impl ImageProxy<ReqwestFetch, SystemLookup> {
    pub fn production() -> Self {
        Self::new(ReqwestFetch::new(), SystemLookup)
    }
}

pub fn image_router<F, R>(proxy: ImageProxy<F, R>) -> Router
where
    F: FetchPoster,
    R: ResolveHost,
{
    Router::new()
        .route("/img", get(handle::<F, R>))
        .with_state(proxy)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImgParams {
    s: ThumbSize,
    u: String,
}

struct ImageQuery {
    size: ThumbSize,
    upstream: String,
}

impl<S> FromRequestParts<S> for ImageQuery
where
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match Query::<ImgParams>::from_request_parts(parts, state).await {
            Ok(Query(params)) => Ok(Self {
                size: params.s,
                upstream: params.u,
            }),
            Err(_) => Err(fail(StatusCode::BAD_REQUEST)),
        }
    }
}

async fn handle<F, R>(
    State(proxy): State<ImageProxy<F, R>>,
    headers: HeaderMap,
    query: ImageQuery,
) -> Response
where
    F: FetchPoster,
    R: ResolveHost,
{
    let allowed = match allow::parse_with(&query.upstream, &proxy.resolve).await {
        Ok(url) => url,
        Err(ImgError::Rejected | ImgError::Upstream) => return fail(StatusCode::BAD_REQUEST),
    };
    let fetched = match proxy.fetch.fetch(&allowed).await {
        Ok(fetched) => fetched,
        Err(error) => {
            eprintln!(
                "Image proxy fetch failed: host={} size={} error={error:?}",
                allowed.host(),
                query.size.as_str()
            );
            return fail(StatusCode::BAD_GATEWAY);
        }
    };
    if fetched.status != StatusCode::OK {
        eprintln!(
            "Image proxy upstream refused request: host={} size={} status={}",
            allowed.host(),
            query.size.as_str(),
            fetched.status
        );
        return fail(if fetched.status == StatusCode::NOT_FOUND {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::BAD_GATEWAY
        });
    }
    let content_type = fetched.content_type;
    let body = fetched.body;
    let size = query.size;
    let bytes = match tokio::task::spawn_blocking(move || resize(&content_type, &body, size)).await
    {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(error)) => {
            eprintln!(
                "Image proxy resize failed: host={} size={} error={error:?}",
                allowed.host(),
                size.as_str()
            );
            return fail(StatusCode::BAD_GATEWAY);
        }
        Err(error) => {
            eprintln!(
                "Image proxy resize worker failed: host={} size={} error={error}",
                allowed.host(),
                size.as_str()
            );
            return fail(StatusCode::BAD_GATEWAY);
        }
    };
    let etag = crate::http::content_etag(&bytes);
    if crate::http::if_none_match_matches(headers.get(header::IF_NONE_MATCH), &etag) {
        return not_modified(&etag);
    }
    image_ok(bytes, &etag)
}

fn image_ok(bytes: Vec<u8>, etag: &str) -> Response {
    let mut response = Response::new(axum::body::Body::from(bytes));
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/webp"));
    insert_cache(headers, etag);
    response
}

fn not_modified(etag: &str) -> Response {
    let mut response = StatusCode::NOT_MODIFIED.into_response();
    insert_cache(response.headers_mut(), etag);
    response
}

fn insert_cache(headers: &mut HeaderMap, etag: &str) {
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(CACHE_CONTROL),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if let Ok(value) = HeaderValue::from_str(etag) {
        headers.insert(header::ETAG, value);
    }
}

fn fail(status: StatusCode) -> Response {
    let mut response = status.into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
