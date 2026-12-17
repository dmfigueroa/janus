mod common;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use common::Fixture;
use tower::ServiceExt;

#[tokio::test]
async fn database_router_serves_sync_as_an_event_stream() {
    let fixture = Fixture::empty();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let response = janus_v2::database_router(database)
        .oneshot(Request::builder().uri("/sync").body(Body::empty()).unwrap())
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/event-stream"
    );
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
    assert_eq!(response.headers()["x-accel-buffering"], "no");
}

#[tokio::test]
async fn creating_a_watchlist_publishes_an_invalidation() {
    let fixture = Fixture::empty();
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());
    let stream = app
        .clone()
        .oneshot(Request::builder().uri("/sync").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(stream.status(), StatusCode::OK);

    let created = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"name":"Live","description":""}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);

    let body = next_event(stream.into_body()).await;
    assert!(body.contains("event: invalidate\n"), "{body}");
    assert!(body.contains("id: 1\n"), "{body}");
    assert!(body.contains(r#""kind":"watchlists""#), "{body}");
    assert!(body.contains(r#""kind":"watch-now""#), "{body}");
    assert!(!body.contains(r#"{"full":true}"#), "{body}");
}

async fn next_event(mut body: Body) -> String {
    use http_body_util::BodyExt;
    let mut collected = String::new();
    while !collected.contains("\n\n") {
        let frame = tokio::time::timeout(std::time::Duration::from_secs(2), body.frame())
            .await
            .expect("timed out waiting for an SSE frame")
            .expect("SSE body closed")
            .expect("SSE frame");
        if let Ok(bytes) = frame.into_data() {
            collected.push_str(std::str::from_utf8(&bytes).unwrap());
        }
    }
    collected
}
