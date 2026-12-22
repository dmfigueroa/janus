use crate::common;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
    response::Response,
};
use common::empty_memory_db;
use http_body_util::BodyExt;
use tower::ServiceExt;

#[tokio::test]
async fn database_router_serves_sync_as_an_event_stream() {
    let database = empty_memory_db().await;
    let response = janus_v2::database_router(database)
        .oneshot(Request::builder().uri("/sync").body(Body::empty()).unwrap())
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "text/event-stream");
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
    assert_eq!(response.headers()["x-accel-buffering"], "no");
}

#[tokio::test]
async fn creating_a_watchlist_publishes_an_invalidation() {
    let app = janus_v2::database_router(empty_memory_db().await);
    let stream = app.clone().oneshot(sync_request(None, "/sync")).await.unwrap();
    assert_eq!(stream.status(), StatusCode::OK);

    let created = post_watchlist(&app, "Live").await;
    assert_eq!(created.status(), StatusCode::OK);

    let mut body = stream.into_body();
    let event = next_event(&mut body).await;
    assert!(event.contains("event: invalidate\n"), "{event}");
    assert!(event.contains("id: 1\n"), "{event}");
    assert!(event.contains(r#""kind":"watchlists""#), "{event}");
    assert!(event.contains(r#""kind":"watch-now""#), "{event}");
    assert!(!event.contains(r#"{"full":true}"#), "{event}");
}

#[tokio::test]
async fn reconnecting_replays_a_missed_watchlist_write() {
    let app = janus_v2::database_router(empty_memory_db().await);
    assert_eq!(post_watchlist(&app, "Live").await.status(), StatusCode::OK);

    let header = app.clone().oneshot(sync_request(Some("0"), "/sync")).await.unwrap();
    let mut header_body = header.into_body();
    let header_event = next_event(&mut header_body).await;
    assert!(header_event.contains("id: 1\n"), "{header_event}");
    assert!(header_event.contains(r#""kind":"watchlists""#), "{header_event}");
    assert!(!header_event.contains(r#"{"full":true}"#), "{header_event}");

    let query = app.clone().oneshot(sync_request(None, "/sync?last=0")).await.unwrap();
    let mut query_body = query.into_body();
    let query_event = next_event(&mut query_body).await;
    assert!(query_event.contains("id: 1\n"), "{query_event}");
    assert!(query_event.contains(r#""kind":"watch-now""#), "{query_event}");
}

#[tokio::test]
async fn a_caught_up_client_waits_for_the_next_write() {
    let app = janus_v2::database_router(empty_memory_db().await);
    assert_eq!(post_watchlist(&app, "Live").await.status(), StatusCode::OK);

    let stream = app.clone().oneshot(sync_request(Some("1"), "/sync")).await.unwrap();
    let mut body = stream.into_body();
    let early = tokio::time::timeout(std::time::Duration::from_millis(80), next_event(&mut body)).await;
    assert!(early.is_err(), "a caught-up stream stays quiet");

    assert_eq!(post_watchlist(&app, "Later").await.status(), StatusCode::OK);
    let event = next_event(&mut body).await;
    assert!(event.contains("id: 2\n"), "{event}");
    assert!(event.contains(r#""kind":"watchlists""#), "{event}");
}

#[tokio::test]
async fn saving_a_lineup_publishes_and_a_rejected_name_does_not() {
    let app = janus_v2::database_router(empty_memory_db().await);
    let stream = app.clone().oneshot(sync_request(None, "/sync")).await.unwrap();
    let mut body = stream.into_body();

    let rejected = post_lineup(&app, r#"{"name":""}"#).await;
    assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
    let early = tokio::time::timeout(std::time::Duration::from_millis(80), next_event(&mut body)).await;
    assert!(early.is_err(), "a rejected lineup does not publish");

    let saved = post_lineup(&app, r#"{"name":"Late Night"}"#).await;
    assert_eq!(saved.status(), StatusCode::OK);
    let event = next_event(&mut body).await;
    assert!(event.contains("event: invalidate\n"), "{event}");
    assert!(event.contains(r#""kind":"lineups""#), "{event}");
    assert!(event.contains(r#""kind":"watch-now""#), "{event}");
    assert!(!event.contains(r#"{"full":true}"#), "{event}");
}

fn sync_request(last_event_id: Option<&str>, uri: &str) -> Request<Body> {
    let mut request = Request::builder().uri(uri);
    if let Some(last_event_id) = last_event_id {
        request = request.header("last-event-id", last_event_id);
    }
    request.body(Body::empty()).unwrap()
}

async fn post_watchlist(app: &axum::Router, name: &str) -> Response {
    app.clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(format!(r#"{{"name":"{name}","description":""}}"#)))
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn post_lineup(app: &axum::Router, body: &'static str) -> Response {
    app.clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/rotations")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn next_event(body: &mut Body) -> String {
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

#[tokio::test]
async fn history_restore_requests_return_full_pages_with_live_refresh_hooks() {
    let database = empty_memory_db().await;
    let lists = janus_v2::Watchlists(database.clone());
    let lineup_id = janus_v2::create_custom_lineup(&lists, "Weekend Queue").await.unwrap();
    let app = janus_v2::database_router(database);

    for (uri, refresh_id) in [
        ("/", r#"id="watch-now-refresh""#),
        (&format!("/?lineup=custom-{lineup_id}"), r#"id="watch-now-refresh""#),
        ("/rotations", r#"id="lineups-refresh""#),
        (&format!("/rotations/custom/{lineup_id}"), r#"id="lineup-detail-refresh""#),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(uri)
                    .header("hx-request", "true")
                    .header("hx-history-restore-request", "true")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "uri={uri}");
        let vary = response.headers()[header::VARY].to_str().unwrap().to_owned();
        assert!(vary.contains("HX-History-Restore-Request"), "uri={uri} vary={vary}");
        let body = String::from_utf8(response.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
        assert!(body.contains("<!doctype html>"), "uri={uri} must return full document");
        assert!(body.contains(refresh_id), "uri={uri} must retain {refresh_id} for live sync");
    }
}

#[tokio::test]
async fn watching_and_rotating_items_publish_watch_now_invalidations() {
    use sea_orm::ConnectionTrait;
    let database = empty_memory_db().await;
    database
        .execute_unprepared(
            "INSERT INTO watchlists(id, name, description, item_order_mode, last_watched_at) \
             VALUES(41, 'Rotation List', '', 'release', '2024-01-01 00:00:00.000'); \
             INSERT INTO watchlist_items(id, watchlist_id, tmdb_id, source, media_type, title, release_date, is_watched) \
             VALUES (101, 41, 'm-1', 'custom', 'movie', 'First Movie', '2020-01-01', 0), \
                    (102, 41, 'm-2', 'custom', 'movie', 'Second Movie', '2021-01-01', 0);",
        )
        .await
        .unwrap();
    let app = janus_v2::database_router(database);

    let stream = app.clone().oneshot(sync_request(None, "/sync")).await.unwrap();
    assert_eq!(stream.status(), StatusCode::OK);
    let mut body = stream.into_body();

    let rotated = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/rotate")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"surface":"watch-now","itemId":101,"action":"watched"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rotated.status(), StatusCode::OK);
    let rotate_event = next_event(&mut body).await;
    assert!(rotate_event.contains("event: invalidate\n"), "{rotate_event}");
    assert!(rotate_event.contains(r#""kind":"watch-now""#), "{rotate_event}");

    let watched = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/102/watched")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"isWatched":true,"updateWatchlistRecency":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(watched.status(), StatusCode::OK);
    let watched_event = next_event(&mut body).await;
    assert!(watched_event.contains("event: invalidate\n"), "{watched_event}");
    assert!(watched_event.contains(r#""kind":"watch-now""#), "{watched_event}");
}
