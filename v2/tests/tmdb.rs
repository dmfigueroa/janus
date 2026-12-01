//! Single Condition coverage for the fixture-backed TMDB client.

use janus_v2::integrations::tmdb::{
    FixtureBody, FixtureRoute, FixtureTransport, TmdbCatalog, TmdbClient, TmdbFailure, TmdbKind,
};
use serde_json::json;

fn movie_page() -> serde_json::Value {
    json!({
        "page": 1,
        "total_pages": 1,
        "total_results": 1,
        "results": [{
            "id": 550,
            "title": "Fight Club",
            "poster_path": "/fight-club.jpg",
            "backdrop_path": "/fight-club-backdrop.jpg",
            "release_date": "1999-10-15",
            "vote_average": 8.4,
            "overview": "An insomniac office worker forms an underground club."
        }]
    })
}

fn configured_client(
    routes: Vec<FixtureRoute>,
) -> (TmdbClient<FixtureTransport>, FixtureTransport) {
    let transport = FixtureTransport::new(routes);
    let client = TmdbClient::with_key(transport.clone(), Some("test-tmdb-key".into()));
    (client, transport)
}

#[tokio::test]
async fn fixture_search_reports_page_totals() {
    let (client, _) = configured_client(vec![FixtureRoute {
        path_contains: "/search/movie".into(),
        body: FixtureBody::Json(movie_page()),
    }]);
    let page = client
        .search(TmdbKind::Movie, "Fight Club", 1)
        .await
        .unwrap();
    assert_eq!(page.total_pages, 1);
    assert_eq!(page.total_results, 1);
    assert_eq!(page.hits.len(), 1);
}

#[tokio::test]
async fn fixture_search_maps_hit_identity() {
    let (client, _) = configured_client(vec![FixtureRoute {
        path_contains: "/search/movie".into(),
        body: FixtureBody::Json(movie_page()),
    }]);
    let page = client
        .search(TmdbKind::Movie, "Fight Club", 1)
        .await
        .unwrap();
    let hit = &page.hits[0];
    assert_eq!(hit.id, "550");
    assert_eq!(hit.media_type, TmdbKind::Movie);
    assert_eq!(hit.title, "Fight Club");
    assert_eq!(hit.year.as_deref(), Some("1999"));
    assert_eq!(hit.release_date.as_deref(), Some("1999-10-15"));
}

#[tokio::test]
async fn fixture_search_builds_image_urls() {
    let (client, _) = configured_client(vec![FixtureRoute {
        path_contains: "/search/movie".into(),
        body: FixtureBody::Json(movie_page()),
    }]);
    let page = client
        .search(TmdbKind::Movie, "Fight Club", 1)
        .await
        .unwrap();
    let hit = &page.hits[0];
    assert_eq!(
        hit.poster.as_deref(),
        Some("https://image.tmdb.org/t/p/w500/fight-club.jpg")
    );
    assert_eq!(
        hit.backdrop.as_deref(),
        Some("https://image.tmdb.org/t/p/w1280/fight-club-backdrop.jpg")
    );
}

#[tokio::test]
async fn fixture_search_requests_safe_query_with_key() {
    let (client, transport) = configured_client(vec![FixtureRoute {
        path_contains: "/search/movie".into(),
        body: FixtureBody::Json(movie_page()),
    }]);
    let _ = client
        .search(TmdbKind::Movie, "Fight Club", 1)
        .await
        .unwrap();
    let calls = transport.calls();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].url.contains("/search/movie"));
    assert!(calls[0].url.contains("query=Fight%20Club"));
    assert!(calls[0].url.contains("include_adult=false"));
    assert_eq!(calls[0].api_key, "test-tmdb-key");
}

#[tokio::test]
async fn missing_key_does_not_call_the_transport() {
    let transport = FixtureTransport::new(vec![FixtureRoute {
        path_contains: "/search/movie".into(),
        body: FixtureBody::Json(movie_page()),
    }]);
    let client = TmdbClient::with_key(transport.clone(), None);
    let error = client
        .search(TmdbKind::Movie, "Fight Club", 1)
        .await
        .unwrap_err();
    assert_eq!(error, TmdbFailure::NotConfigured);
    assert!(transport.calls().is_empty());
}

#[tokio::test]
async fn malformed_movie_json_is_unavailable() {
    let (client, _) = configured_client(vec![FixtureRoute {
        path_contains: "/movie/404".into(),
        body: FixtureBody::Json(json!({"invalid": true})),
    }]);
    let error = client.movie(404).await.unwrap_err();
    assert_eq!(error, TmdbFailure::Unavailable);
}

#[tokio::test]
async fn malformed_search_json_is_unavailable() {
    let (client, _) = configured_client(vec![FixtureRoute {
        path_contains: "/search/tv".into(),
        body: FixtureBody::Json(json!({"invalid": true})),
    }]);
    let error = client.search(TmdbKind::Tv, "show", 1).await.unwrap_err();
    assert_eq!(error, TmdbFailure::Unavailable);
}

#[tokio::test]
async fn transport_failure_is_unavailable() {
    let (client, _) = configured_client(vec![FixtureRoute {
        path_contains: "/movie/".into(),
        body: FixtureBody::Unavailable,
    }]);
    let error = client.movie(550).await.unwrap_err();
    assert_eq!(error, TmdbFailure::Unavailable);
}

#[tokio::test]
async fn movie_payload_keeps_provider_poster_path() {
    let (client, _) = configured_client(vec![FixtureRoute {
        path_contains: "/movie/550".into(),
        body: FixtureBody::Json(json!({
            "title": "Fight Club",
            "poster_path": "/fight-club.jpg",
            "release_date": "1999-10-15",
            "vote_average": 8.4,
            "runtime": 139
        })),
    }]);
    let movie = client.movie(550).await.unwrap();
    assert_eq!(movie.title, "Fight Club");
    assert_eq!(movie.poster_path.as_deref(), Some("/fight-club.jpg"));
    assert_eq!(movie.runtime, 139);
}

#[tokio::test]
async fn season_payload_keeps_provider_episode_fields() {
    let (client, _) = configured_client(vec![FixtureRoute {
        path_contains: "/tv/1399/season/1".into(),
        body: FixtureBody::Json(json!({
            "episodes": [{
                "id": 1002,
                "name": "Second",
                "season_number": 1,
                "episode_number": 2,
                "still_path": null,
                "air_date": "2011-04-24",
                "vote_average": 8.1,
                "runtime": 60
            }]
        })),
    }]);
    let episodes = client.season(1399, 1).await.unwrap();
    assert_eq!(episodes[0].id, "1002");
    assert_eq!(episodes[0].still_path, None);
    assert_eq!(episodes[0].runtime, 60);
}
