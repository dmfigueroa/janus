use janus_v2::integrations::Providers;
use janus_v2::integrations::tmdb::{FixtureBody, FixtureRoute, FixtureTransport, TmdbClient};
use janus_v2::search::{
    DEPRECATED_MEDIA_MESSAGE, EMPTY_QUERY_MESSAGE, MediaProvider, MediaSearchOutcome, PROVIDER_UNAVAILABLE_MESSAGE,
    SearchableMediaType, local_rejection, normalize_page, search_media,
};
use serde_json::json;
use std::sync::Arc;

fn catalog(routes: Vec<FixtureRoute>) -> (TmdbClient<FixtureTransport>, FixtureTransport) {
    let transport = FixtureTransport::new(routes);
    let client = TmdbClient::with_key(transport.clone(), Some("test-tmdb-key".into()));
    (client, transport)
}

fn providers(client: TmdbClient<FixtureTransport>) -> Providers {
    Providers::tmdb_only(Arc::new(client))
}

#[test]
fn local_rejection_precedence_and_active_tabs() {
    let empty = local_rejection("", SearchableMediaType::Anime, normalize_page(0)).unwrap();
    assert_eq!((empty.status(), empty.page(), empty.message()), ("empty_query", 1, Some(EMPTY_QUERY_MESSAGE)));

    let deprecated = local_rejection("naruto", SearchableMediaType::Manga, 2).unwrap();
    assert_eq!(
        (deprecated.status(), deprecated.page(), deprecated.message()),
        ("deprecated_media_type", 2, Some(DEPRECATED_MEDIA_MESSAGE))
    );

    for media_type in [SearchableMediaType::Book, SearchableMediaType::Movie] {
        assert!(local_rejection("query", media_type, 1).is_none());
    }
    let labels: Vec<_> = SearchableMediaType::tabs().iter().map(|media_type| media_type.label()).collect();
    assert_eq!(labels, ["Movies", "TV", "Games", "Books", "Comics"]);
}

#[tokio::test]
async fn movie_search_normalizes_pagination_and_maps_hit() {
    let (client, transport) = catalog(vec![FixtureRoute {
        path_contains: "/search/movie".into(),
        body: FixtureBody::Json(json!({
            "page": 4,
            "total_pages": 0,
            "total_results": 1,
            "results": [{"id": 550, "title": "Fight Club", "poster_path": "/fight.jpg", "release_date": "1999-10-15", "vote_average": 8.4, "overview": "Club."}]
        })),
    }]);
    let outcome = search_media(&providers(client), " fight club ", SearchableMediaType::Movie, 0).await;
    let MediaSearchOutcome::Results { page, total_pages, total_results, results } = outcome else {
        panic!("expected results, got {}", outcome.status());
    };
    assert_eq!((page, total_pages, total_results), (1, 1, 1));
    assert_eq!(
        (results[0].id.as_str(), results[0].provider, results[0].year.as_deref()),
        ("550", MediaProvider::Tmdb, Some("1999"))
    );
    assert!(transport.calls()[0].url.contains("page=1") && transport.calls()[0].url.contains("query=fight%20club"));
}

#[tokio::test]
async fn rejected_and_unavailable_searches_handle_provider_errors() {
    let (client, transport) = catalog(vec![FixtureRoute {
        path_contains: "/search/tv".into(),
        body: FixtureBody::Json(json!({"results": "nope"})),
    }]);
    let empty = search_media(&providers(client), "   ", SearchableMediaType::Book, 3).await;
    assert_eq!((empty.status(), empty.page()), ("empty_query", 3));
    assert!(transport.calls().is_empty());

    let (client, transport) = catalog(vec![]);
    assert_eq!(
        search_media(&providers(client), "naruto", SearchableMediaType::Anime, 1).await.status(),
        "deprecated_media_type"
    );
    assert!(transport.calls().is_empty());

    let (client, transport) = catalog(vec![]);
    let game = search_media(&providers(client), "Hades", SearchableMediaType::Game, 1).await;
    assert_eq!((game.status(), game.message()), ("provider_unavailable", Some(PROVIDER_UNAVAILABLE_MESSAGE)));
    assert!(transport.calls().is_empty());

    let (client, _) = catalog(vec![FixtureRoute {
        path_contains: "/search/tv".into(),
        body: FixtureBody::Json(json!({"results": "nope"})),
    }]);
    let malformed = search_media(&providers(client), "thrones", SearchableMediaType::Tv, 2).await;
    assert_eq!((malformed.status(), malformed.page()), ("provider_unavailable", 2));

    let unconfigured_transport = FixtureTransport::new(vec![]);
    let unconfigured = TmdbClient::with_key(unconfigured_transport.clone(), None);
    assert_eq!(
        search_media(&providers(unconfigured), "fight", SearchableMediaType::Movie, 1).await.status(),
        "provider_unavailable"
    );
    assert!(unconfigured_transport.calls().is_empty());
}
