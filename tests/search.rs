//! Single Condition coverage for `janus_v2::search` over a fixture TMDB client.

use janus_v2::integrations::Providers;
use janus_v2::integrations::tmdb::{FixtureBody, FixtureRoute, FixtureTransport, TmdbClient};
use janus_v2::search::{
    DEPRECATED_MEDIA_MESSAGE, EMPTY_QUERY_MESSAGE, MediaProvider, MediaSearchOutcome,
    PROVIDER_UNAVAILABLE_MESSAGE, SearchableMediaType, local_rejection, normalize_page,
    search_media,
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

fn fight_club() -> serde_json::Value {
    json!({
        "page": 4,
        "total_pages": 0,
        "total_results": 1,
        "results": [{
            "id": 550,
            "title": "Fight Club",
            "poster_path": "/fight.jpg",
            "backdrop_path": null,
            "release_date": "1999-10-15",
            "vote_average": 8.4,
            "overview": "Club."
        }]
    })
}

#[test]
fn empty_query_wins_over_a_deprecated_type() {
    let outcome = local_rejection("", SearchableMediaType::Anime, normalize_page(0)).unwrap();
    assert_eq!(outcome.status(), "empty_query");
    assert_eq!(outcome.page(), 1);
    assert_eq!(outcome.message(), Some(EMPTY_QUERY_MESSAGE));
}

#[test]
fn deprecated_types_keep_their_message() {
    let outcome = local_rejection("naruto", SearchableMediaType::Manga, 2).unwrap();
    assert_eq!(outcome.status(), "deprecated_media_type");
    assert_eq!(outcome.message(), Some(DEPRECATED_MEDIA_MESSAGE));
    assert_eq!(outcome.page(), 2);
}

#[test]
fn active_types_are_not_local_rejections() {
    for media_type in [SearchableMediaType::Book, SearchableMediaType::Movie] {
        assert!(
            local_rejection("query", media_type, 1).is_none(),
            "{media_type:?}"
        );
    }
}

#[test]
fn tabs_omit_deprecated_categories() {
    let labels: Vec<_> = SearchableMediaType::tabs()
        .iter()
        .map(|media_type| media_type.label())
        .collect();
    assert_eq!(labels, ["Movies", "TV", "Games", "Books", "Comics"]);
}

#[tokio::test]
async fn movie_search_normalizes_page_zero_to_one() {
    let (client, _) = catalog(vec![FixtureRoute {
        path_contains: "/search/movie".into(),
        body: FixtureBody::Json(fight_club()),
    }]);
    let outcome = search_media(
        &providers(client),
        " fight club ",
        SearchableMediaType::Movie,
        0,
    )
    .await;
    let MediaSearchOutcome::Results { page, .. } = outcome else {
        panic!("expected results, got {}", outcome.status());
    };
    assert_eq!(page, 1);
}

#[tokio::test]
async fn movie_search_uses_a_minimum_page_count_of_one() {
    let (client, _) = catalog(vec![FixtureRoute {
        path_contains: "/search/movie".into(),
        body: FixtureBody::Json(fight_club()),
    }]);
    let outcome = search_media(
        &providers(client),
        " fight club ",
        SearchableMediaType::Movie,
        0,
    )
    .await;
    let MediaSearchOutcome::Results {
        total_pages,
        total_results,
        ..
    } = outcome
    else {
        panic!("expected results, got {}", outcome.status());
    };
    assert_eq!(total_pages, 1);
    assert_eq!(total_results, 1);
}

#[tokio::test]
async fn movie_search_maps_the_first_hit() {
    let (client, _) = catalog(vec![FixtureRoute {
        path_contains: "/search/movie".into(),
        body: FixtureBody::Json(fight_club()),
    }]);
    let outcome = search_media(
        &providers(client),
        " fight club ",
        SearchableMediaType::Movie,
        0,
    )
    .await;
    let MediaSearchOutcome::Results { results, .. } = outcome else {
        panic!("expected results, got {}", outcome.status());
    };
    assert_eq!(results[0].id, "550");
    assert_eq!(results[0].provider, MediaProvider::Tmdb);
    assert_eq!(results[0].year.as_deref(), Some("1999"));
}

#[tokio::test]
async fn movie_search_requests_trimmed_query_on_page_one() {
    let (client, transport) = catalog(vec![FixtureRoute {
        path_contains: "/search/movie".into(),
        body: FixtureBody::Json(fight_club()),
    }]);
    let _ = search_media(
        &providers(client),
        " fight club ",
        SearchableMediaType::Movie,
        0,
    )
    .await;
    assert!(transport.calls()[0].url.contains("page=1"));
    assert!(transport.calls()[0].url.contains("query=fight%20club"));
}

#[tokio::test]
async fn empty_query_does_not_call_tmdb() {
    let (client, transport) = catalog(vec![]);
    let empty = search_media(&providers(client), "   ", SearchableMediaType::Book, 3).await;
    assert_eq!(empty.status(), "empty_query");
    assert_eq!(empty.page(), 3);
    assert!(transport.calls().is_empty());
}

#[tokio::test]
async fn deprecated_media_does_not_call_tmdb() {
    let (client, transport) = catalog(vec![]);
    let deprecated =
        search_media(&providers(client), "naruto", SearchableMediaType::Anime, 1).await;
    assert_eq!(deprecated.status(), "deprecated_media_type");
    assert!(transport.calls().is_empty());
}

#[tokio::test]
async fn unsupported_provider_does_not_call_tmdb() {
    let (client, transport) = catalog(vec![]);
    let game = search_media(&providers(client), "Hades", SearchableMediaType::Game, 1).await;
    assert_eq!(game.status(), "provider_unavailable");
    assert_eq!(game.message(), Some(PROVIDER_UNAVAILABLE_MESSAGE));
    assert!(transport.calls().is_empty());
}

#[tokio::test]
async fn malformed_tmdb_json_is_provider_unavailable() {
    let (client, _) = catalog(vec![FixtureRoute {
        path_contains: "/search/tv".into(),
        body: FixtureBody::Json(json!({"results": "nope"})),
    }]);
    let outcome = search_media(&providers(client), "thrones", SearchableMediaType::Tv, 2).await;
    assert_eq!(outcome.status(), "provider_unavailable");
    assert_eq!(outcome.page(), 2);
}

#[tokio::test]
async fn missing_tmdb_key_is_provider_unavailable() {
    let transport = FixtureTransport::new(vec![FixtureRoute {
        path_contains: "/search/movie".into(),
        body: FixtureBody::Json(fight_club()),
    }]);
    let client = TmdbClient::with_key(transport.clone(), None);
    let outcome = search_media(&providers(client), "fight", SearchableMediaType::Movie, 1).await;
    assert_eq!(outcome.status(), "provider_unavailable");
    assert!(transport.calls().is_empty());
}
