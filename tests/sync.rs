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
