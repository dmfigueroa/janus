use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Method, Request, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use http_body_util::BodyExt;
use janus_v2::http::{
    API_VARY, FormOrJson, Representation, ResponseFormat, revalidate_html, see_other,
    select_representation,
};
use serde::{Deserialize, Serialize};
use tower::ServiceExt;

#[derive(Deserialize, Serialize)]
struct Input {
    count: i64,
}

async fn handler(
    format: ResponseFormat,
    FormOrJson(input): FormOrJson<Input>,
) -> Result<Response, StatusCode> {
    format
        .respond(&input, async {
            Ok(Html(format!("<p>{}</p>", input.count)))
        })
        .await
}

async fn navigation_handler(format: ResponseFormat) -> Response {
    let representation = format.representation();
    format
        .respond(&Input { count: 3 }, async move {
            Ok::<_, StatusCode>(Html(match representation {
                Representation::Html => "<p>fragment</p>".to_string(),
                Representation::Page | Representation::Json => "<html>page</html>".to_string(),
            }))
        })
        .await
        .unwrap()
}

async fn json_only_handler(
    format: ResponseFormat,
    FormOrJson(input): FormOrJson<Input>,
) -> Response {
    format
        .respond(
            &input,
            std::future::ready(Err::<Html<String>, _>(StatusCode::INTERNAL_SERVER_ERROR)),
        )
        .await
        .unwrap()
}

async fn post_body(
    content_type: &str,
    body: &str,
    header_name: &str,
    header_value: &str,
) -> Response {
    Router::new()
        .route("/", post(handler))
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/")
                .header(header::CONTENT_TYPE, content_type)
                .header(header_name, header_value)
                .body(Body::from(body.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn json_body_accept_json_returns_json() {
    let response = post_body(
        "application/json",
        r#"{"count":3}"#,
        "accept",
        "application/json",
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::VARY], "HX-Request, Accept");
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(bytes.as_ref(), br#"{"count":3}"#);
}

#[tokio::test]
async fn form_body_accept_html_returns_markup() {
    let response = post_body(
        "application/x-www-form-urlencoded",
        "count=3",
        "accept",
        "text/html",
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(bytes.as_ref(), b"<p>3</p>");
}

#[tokio::test]
async fn hx_request_selects_html_for_mutations() {
    for content_type in ["application/json", "application/x-www-form-urlencoded"] {
        let body = if content_type.starts_with("application/json") {
            r#"{"count":3}"#
        } else {
            "count=3"
        };
        let response = post_body(content_type, body, "hx-request", "true").await;
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(bytes.as_ref(), b"<p>3</p>", "{content_type}");
    }
}

#[tokio::test]
async fn hx_request_false_keeps_json_for_mutations() {
    let response = post_body("application/json", r#"{"count":3}"#, "hx-request", "false").await;
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(bytes.as_ref(), br#"{"count":3}"#);
}

#[tokio::test]
async fn navigation_defaults_to_a_full_page() {
    for headers in [vec![], vec![("accept", "text/html")]] {
        let request = headers
            .iter()
            .fold(
                Request::builder().uri("/").method("GET"),
                |request, (name, value)| request.header(*name, *value),
            )
            .body(Body::empty())
            .unwrap();
        let response = Router::new()
            .route("/", get(navigation_handler))
            .oneshot(request)
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::VARY],
            "HX-Request, HX-History-Restore-Request, Accept"
        );
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(bytes.as_ref(), b"<html>page</html>", "{headers:?}");
    }
}

#[tokio::test]
async fn navigation_accept_json_returns_json() {
    for headers in [
        vec![("accept", "application/json")],
        vec![("accept", "text/html, application/json")],
    ] {
        let request = headers
            .iter()
            .fold(
                Request::builder().uri("/").method("GET"),
                |request, (name, value)| request.header(*name, *value),
            )
            .body(Body::empty())
            .unwrap();
        let response = Router::new()
            .route("/", get(navigation_handler))
            .oneshot(request)
            .await
            .unwrap();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(bytes.as_ref(), br#"{"count":3}"#, "{headers:?}");
    }
}

#[tokio::test]
async fn navigation_hx_request_returns_a_fragment() {
    for headers in [
        vec![("hx-request", "true")],
        vec![("hx-request", "true"), ("accept", "application/json")],
    ] {
        let request = headers
            .iter()
            .fold(
                Request::builder().uri("/").method("GET"),
                |request, (name, value)| request.header(*name, *value),
            )
            .body(Body::empty())
            .unwrap();
        let response = Router::new()
            .route("/", get(navigation_handler))
            .oneshot(request)
            .await
            .unwrap();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(bytes.as_ref(), b"<p>fragment</p>", "{headers:?}");
    }
}

#[tokio::test]
async fn history_restore_navigation_returns_a_full_page() {
    for headers in [
        vec![
            ("hx-request", "true"),
            ("hx-history-restore-request", "true"),
        ],
        vec![
            ("hx-request", "true"),
            ("hx-history-restore-request", "true"),
            ("accept", "application/json"),
        ],
        vec![
            ("hx-history-restore-request", "true"),
            ("accept", "application/json"),
        ],
    ] {
        let request = headers
            .iter()
            .fold(
                Request::builder().uri("/").method("GET"),
                |request, (name, value)| request.header(*name, *value),
            )
            .body(Body::empty())
            .unwrap();
        let response = Router::new()
            .route("/", get(navigation_handler))
            .oneshot(request)
            .await
            .unwrap();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(bytes.as_ref(), b"<html>page</html>", "{headers:?}");
    }
}

#[tokio::test]
async fn head_navigation_advertises_the_get_representation() {
    let response = Router::new()
        .route("/", get(navigation_handler))
        .oneshot(
            Request::builder()
                .method("HEAD")
                .uri("/")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    assert_eq!(
        response.headers()[header::VARY],
        "HX-Request, HX-History-Restore-Request, Accept"
    );
}

#[test]
fn history_restore_always_selects_the_page_representation() {
    for headers in [
        vec![("hx-history-restore-request", "true")],
        vec![
            ("hx-history-restore-request", "true"),
            ("hx-request", "true"),
        ],
        vec![
            ("hx-history-restore-request", "true"),
            ("hx-request", "true"),
            ("accept", "application/json"),
        ],
    ] {
        let headers = headers
            .into_iter()
            .fold(HeaderMap::new(), |mut map, (name, value)| {
                map.append(name, value.parse().unwrap());
                map
            });
        assert_eq!(
            select_representation(&Method::GET, &headers).representation(),
            Representation::Page
        );
    }
}

#[tokio::test]
async fn malformed_bodies_preserve_axum_rejections() {
    for (content_type, body, expected) in [
        ("application/json", "{", StatusCode::BAD_REQUEST),
        (
            "application/json",
            r#"{"count":"bad"}"#,
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "application/x-www-form-urlencoded",
            "count=bad",
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        ("text/plain", "count=3", StatusCode::UNSUPPORTED_MEDIA_TYPE),
    ] {
        let response = Router::new()
            .route("/", post(handler))
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/")
                    .header(header::CONTENT_TYPE, content_type)
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), expected, "{content_type} {body}");
    }
}

#[tokio::test]
async fn json_does_not_load_or_render_html() {
    let response = Router::new()
        .route("/", post(json_only_handler))
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"count":3}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
    assert_eq!(response.headers()[header::VARY], "HX-Request, Accept");
}

#[tokio::test]
async fn see_other_advertises_api_vary() {
    let response = see_other("/watchlists");
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()[header::LOCATION], "/watchlists");
    assert_eq!(response.headers()[header::VARY], API_VARY);
}

#[tokio::test]
async fn revalidate_html_skips_etag_when_status_is_not_ok() {
    async fn not_found() -> Response {
        (StatusCode::NOT_FOUND, Html("<p>missing</p>".to_owned())).into_response()
    }
    let response = Router::new()
        .route("/", get(not_found))
        .layer(axum::middleware::from_fn(revalidate_html))
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(response.headers().get(header::ETAG).is_none());
    assert!(response.headers().get(header::CACHE_CONTROL).is_none());
}

#[tokio::test]
async fn revalidate_html_preserves_handler_provided_etag() {
    async fn pretagged() -> Response {
        (
            [
                (header::ETAG, "\"revision-1\""),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            Html("<p>fast</p>".to_owned()),
        )
            .into_response()
    }
    let response = Router::new()
        .route("/", get(pretagged))
        .layer(axum::middleware::from_fn(revalidate_html))
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::ETAG], "\"revision-1\"");
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(bytes.as_ref(), b"<p>fast</p>");
}
