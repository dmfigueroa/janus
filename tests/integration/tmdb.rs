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

fn configured_client(routes: Vec<FixtureRoute>) -> (TmdbClient<FixtureTransport>, FixtureTransport) {
    let transport = FixtureTransport::new(routes);
    let client = TmdbClient::with_key(transport.clone(), Some("test-tmdb-key".into()));
    (client, transport)
}

#[tokio::test]
async fn search_maps_totals_identity_images_and_query_params() {
    let (client, transport) = configured_client(vec![FixtureRoute {
        path_contains: "/search/movie".into(),
        body: FixtureBody::Json(movie_page()),
    }]);
    let page = client.search(TmdbKind::Movie, "Fight Club", 1).await.unwrap();
    assert_eq!((page.total_pages, page.total_results, page.hits.len()), (1, 1, 1));
    let hit = &page.hits[0];
    assert_eq!((hit.id.as_str(), hit.media_type, hit.title.as_str()), ("550", TmdbKind::Movie, "Fight Club"));
    assert_eq!((hit.year.as_deref(), hit.release_date.as_deref()), (Some("1999"), Some("1999-10-15")));
    assert_eq!(hit.poster.as_deref(), Some("https://image.tmdb.org/t/p/w500/fight-club.jpg"));
    assert_eq!(hit.backdrop.as_deref(), Some("https://image.tmdb.org/t/p/w1280/fight-club-backdrop.jpg"));
    let calls = transport.calls();
    assert_eq!(calls.len(), 1);
    assert!(
        calls[0].url.contains("/search/movie")
            && calls[0].url.contains("query=Fight%20Club")
            && calls[0].url.contains("include_adult=false")
    );
    assert_eq!(calls[0].api_key, "test-tmdb-key");
}

#[tokio::test]
async fn movie_and_season_payloads_keep_provider_fields() {
    let (client, _) = configured_client(vec![
        FixtureRoute {
            path_contains: "/movie/550".into(),
            body: FixtureBody::Json(
                json!({"title": "Fight Club", "poster_path": "/fight-club.jpg", "release_date": "1999-10-15", "vote_average": 8.4, "runtime": 139}),
            ),
        },
        FixtureRoute {
            path_contains: "/tv/1399/season/1".into(),
            body: FixtureBody::Json(
                json!({"episodes": [{"id": 1002, "name": "Second", "season_number": 1, "episode_number": 2, "still_path": null, "air_date": "2011-04-24", "vote_average": 8.1, "runtime": 60}]}),
            ),
        },
    ]);
    let movie = client.movie(550).await.unwrap();
    assert_eq!(
        (movie.title.as_str(), movie.poster_path.as_deref(), movie.runtime),
        ("Fight Club", Some("/fight-club.jpg"), 139)
    );
    let episodes = client.season(1399, 1).await.unwrap();
    assert_eq!((episodes[0].id.as_str(), episodes[0].still_path.as_deref(), episodes[0].runtime), ("1002", None, 60));
}

#[tokio::test]
async fn missing_key_malformed_json_and_transport_failure_map_errors() {
    let transport = FixtureTransport::new(vec![FixtureRoute {
        path_contains: "/search/movie".into(),
        body: FixtureBody::Json(movie_page()),
    }]);
    let unconfigured = TmdbClient::with_key(transport.clone(), None);
    assert_eq!(unconfigured.search(TmdbKind::Movie, "Fight Club", 1).await.unwrap_err(), TmdbFailure::NotConfigured);
    assert!(transport.calls().is_empty());

    let (client, _) = configured_client(vec![
        FixtureRoute { path_contains: "/movie/404".into(), body: FixtureBody::Json(json!({"invalid": true})) },
        FixtureRoute { path_contains: "/search/tv".into(), body: FixtureBody::Json(json!({"invalid": true})) },
        FixtureRoute { path_contains: "/movie/".into(), body: FixtureBody::Unavailable },
    ]);
    assert_eq!(client.movie(404).await.unwrap_err(), TmdbFailure::Unavailable);
    assert_eq!(client.search(TmdbKind::Tv, "show", 1).await.unwrap_err(), TmdbFailure::Unavailable);
    assert_eq!(client.movie(550).await.unwrap_err(), TmdbFailure::Unavailable);
}
