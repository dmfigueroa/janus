use crate::common::seeded_memory_db;
use http_body_util::BodyExt;
use janus_v2::integrations::tmdb::{FixtureBody, FixtureRoute, FixtureTransport, TmdbClient};
use serde_json::{Value, json};
use std::sync::Arc;

async fn call_search(app: &axum::Router, session: &str, id: i64, arguments: Value) -> Value {
    let response = crate::common::rpc(
        app,
        json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": "search_media", "arguments": arguments}}),
        Some(session),
    )
    .await;
    let payload: Value = serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(payload.get("error").is_none() && payload["result"]["isError"] != json!(true), "{payload}");
    let text: Value = serde_json::from_str(payload["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(text, payload["result"]["structuredContent"]);
    payload["result"]["structuredContent"].clone()
}

#[tokio::test]
async fn media_search_tmdb_movie_page2_hit() {
    let transport = FixtureTransport::new(vec![FixtureRoute {
        path_contains: "/search/movie".into(),
        body: FixtureBody::Json(json!({
            "page": 1, "total_pages": 3, "total_results": 41,
            "results": [{"id": 550, "title": "Fight Club", "poster_path": "/fight-club.jpg", "backdrop_path": "/backdrop.jpg", "release_date": "1999-10-15", "vote_average": 8.4, "overview": "An insomniac office worker forms an underground club."}]
        })),
    }]);
    let app = janus_v2::database_router_with(
        seeded_memory_db().await,
        Arc::new(TmdbClient::with_key(transport.clone(), Some("test-tmdb-key".into()))),
    );
    let session = crate::common::mcp_session(&app, "media-search-hit").await;
    let found = call_search(&app, &session, 3, json!({"query": "Fight Club", "mediaType": "movie", "page": 2})).await;
    assert_eq!(found["page"], 2);
    assert_eq!(found["results"][0]["posterImage"], "https://image.tmdb.org/t/p/w500/fight-club.jpg");
    assert!(transport.calls()[0].url.contains("/search/movie") && transport.calls()[0].url.contains("page=2"));
}

#[tokio::test]
async fn media_search_error_envelopes() {
    let transport = FixtureTransport::new(vec![FixtureRoute {
        path_contains: "/search/tv".into(),
        body: FixtureBody::Json(json!({"invalid": true})),
    }]);
    let app = janus_v2::database_router_with(
        seeded_memory_db().await,
        Arc::new(TmdbClient::with_key(transport.clone(), Some("test-tmdb-key".into()))),
    );
    let session = crate::common::mcp_session(&app, "media-search-errors").await;
    assert_eq!(
        call_search(&app, &session, 4, json!({"query": "   ", "mediaType": "book"})).await["code"],
        "empty_query"
    );
    assert_eq!(
        call_search(&app, &session, 5, json!({"query": "Cowboy Bebop", "mediaType": "anime"})).await["code"],
        "deprecated_media_type"
    );
    assert_eq!(
        call_search(&app, &session, 6, json!({"query": "Hades", "mediaType": "game", "page": 1})).await["code"],
        "provider_unavailable"
    );
    assert!(transport.calls().is_empty());
    assert_eq!(
        call_search(&app, &session, 7, json!({"query": "Thrones", "mediaType": "tv"})).await["code"],
        "provider_unavailable"
    );
    assert_eq!(transport.calls().len(), 1);
}
