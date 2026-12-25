use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use http_body_util::BodyExt;
use janus_v2::http::{API_VARY, FormOrJson, Representation, ResponseFormat, revalidate_html, see_other};
use serde::{Deserialize, Serialize};
use tower::ServiceExt;

#[derive(Deserialize, Serialize)]
struct Input {
    count: i64,
}

async fn handler(format: ResponseFormat, FormOrJson(input): FormOrJson<Input>) -> Result<Response, StatusCode> {
    format.respond(&input, async { Ok(Html(format!("<p>{}</p>", input.count))) }).await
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

async fn json_only_handler(format: ResponseFormat, FormOrJson(input): FormOrJson<Input>) -> Response {
    format.respond(&input, std::future::ready(Err::<Html<String>, _>(StatusCode::INTERNAL_SERVER_ERROR))).await.unwrap()
}

async fn post_body(content_type: &str, body: &str, header_name: &str, header_value: &str) -> Response {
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
async fn mutation_content_negotiation() {
    for (content_type, body, header_name, header_value, expected) in [
        ("application/json", r#"{"count":3}"#, "accept", "application/json", &br#"{"count":3}"#[..]),
        ("application/x-www-form-urlencoded", "count=3", "accept", "text/html", b"<p>3</p>"),
        ("application/json", r#"{"count":3}"#, "hx-request", "true", b"<p>3</p>"),
        ("application/x-www-form-urlencoded", "count=3", "hx-request", "true", b"<p>3</p>"),
        ("application/json", r#"{"count":3}"#, "hx-request", "false", br#"{"count":3}"#),
    ] {
        let response = post_body(content_type, body, header_name, header_value).await;
        assert_eq!(response.status(), StatusCode::OK, "{content_type} {header_name}={header_value}");
        assert_eq!(response.headers()[header::VARY], "HX-Request, Accept");
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(bytes.as_ref(), expected, "{content_type} {header_name}={header_value}");
    }
}

#[tokio::test]
async fn navigation_and_history_restore_negotiation() {
    let cases = [
        (vec![], &b"<html>page</html>"[..]),
        (vec![("accept", "text/html")], b"<html>page</html>"),
        (vec![("accept", "application/json")], br#"{"count":3}"#),
        (vec![("accept", "text/html, application/json")], br#"{"count":3}"#),
        (vec![("hx-request", "true")], b"<p>fragment</p>"),
        (vec![("hx-request", "true"), ("accept", "application/json")], b"<p>fragment</p>"),
        (vec![("hx-request", "true"), ("hx-history-restore-request", "true")], b"<html>page</html>"),
        (
            vec![("hx-request", "true"), ("hx-history-restore-request", "true"), ("accept", "application/json")],
            b"<html>page</html>",
        ),
        (vec![("hx-history-restore-request", "true"), ("accept", "application/json")], b"<html>page</html>"),
    ];
    for (headers, expected) in cases {
        let request = headers
            .iter()
            .fold(Request::builder().uri("/").method("GET"), |request, (name, value)| request.header(*name, *value))
            .body(Body::empty())
            .unwrap();
        let response = Router::new().route("/", get(navigation_handler)).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::VARY], "HX-Request, HX-History-Restore-Request, Accept");
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(bytes.as_ref(), expected, "{headers:?}");
    }

    let head = Router::new()
        .route("/", get(navigation_handler))
        .oneshot(Request::builder().method("HEAD").uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(head.status(), StatusCode::OK);
    assert!(head.headers()[header::CONTENT_TYPE].to_str().unwrap().starts_with("text/html"));
    assert_eq!(head.headers()[header::VARY], "HX-Request, HX-History-Restore-Request, Accept");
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
async fn revalidate_html_etag_rules() {
    async fn not_found() -> Response {
        (StatusCode::NOT_FOUND, Html("<p>missing</p>".to_owned())).into_response()
    }
    async fn pretagged() -> Response {
        ([(header::ETAG, "\"revision-1\""), (header::CACHE_CONTROL, "no-cache")], Html("<p>fast</p>".to_owned()))
            .into_response()
    }

    let missing = Router::new()
        .route("/", get(not_found))
        .layer(axum::middleware::from_fn(revalidate_html))
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    assert!(missing.headers().get(header::ETAG).is_none());
    assert!(missing.headers().get(header::CACHE_CONTROL).is_none());

    let tagged = Router::new()
        .route("/", get(pretagged))
        .layer(axum::middleware::from_fn(revalidate_html))
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(tagged.status(), StatusCode::OK);
    assert_eq!(tagged.headers()[header::ETAG], "\"revision-1\"");
    assert_eq!(tagged.headers()[header::CACHE_CONTROL], "no-cache");
    let bytes = tagged.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(bytes.as_ref(), b"<p>fast</p>");
}
