//! Fixture-backed RAWG client: URLs, mapping, and ID validation.

use janus_v2::integrations::rawg::{
    FixtureBody, FixtureRoute, FixtureTransport, RawgCatalog, RawgClient, RawgFailure,
};
use serde_json::json;

fn client(routes: Vec<FixtureRoute>) -> (RawgClient<FixtureTransport>, FixtureTransport) {
    let transport = FixtureTransport::new(routes);
    let client = RawgClient::with_key(transport.clone(), Some("test-rawg-key".into()));
    (client, transport)
}

fn search_page() -> serde_json::Value {
    json!({
        "count": 41,
        "results": [{
            "id": 3498,
            "name": "Grand Theft Auto V",
            "background_image": "https://media.rawg.io/gta.jpg",
            "released": "2013-09-17",
            "rating": 4.3
        }]
    })
}

#[tokio::test]
async fn search_requests_page_and_maps_hit() {
    let (client, transport) = client(vec![FixtureRoute {
        path_contains: "/api/games?search=".into(),
        body: FixtureBody::Json(search_page()),
    }]);
    let page = client.search("Grand Theft Auto V", 2).await.unwrap();
    assert_eq!(page.total_results, 41);
    assert_eq!(page.hits.len(), 1);
    let hit = &page.hits[0];
    assert_eq!(hit.id, "3498");
    assert_eq!(hit.title, "Grand Theft Auto V");
    assert_eq!(hit.poster.as_deref(), Some("https://media.rawg.io/gta.jpg"));
    assert_eq!(hit.year.as_deref(), Some("2013"));
    assert_eq!(hit.release_date.as_deref(), Some("2013-09-17"));
    assert_eq!(hit.rating, Some(8.6));
    assert_eq!(hit.overview, None);
    let calls = transport.calls();
    assert_eq!(calls.len(), 1);
    assert!(
        calls[0]
            .url
            .contains("/api/games?search=Grand%20Theft%20Auto%20V")
    );
    assert!(calls[0].url.contains("page=2"));
    assert!(calls[0].url.contains("page_size=20"));
    assert_eq!(calls[0].api_key, "test-rawg-key");
}

#[tokio::test]
async fn zero_rating_is_absent() {
    let (client, _) = client(vec![FixtureRoute {
        path_contains: "/api/games?search=".into(),
        body: FixtureBody::Json(json!({
            "count": 1,
            "results": [{"id": 1, "name": "No Rating", "rating": 0}]
        })),
    }]);
    let page = client.search("No Rating", 1).await.unwrap();
    assert_eq!(page.hits[0].rating, None);
    assert_eq!(page.hits[0].poster, None);
    assert_eq!(page.hits[0].year, None);
}

#[tokio::test]
async fn details_request_a_numeric_id() {
    let (client, transport) = client(vec![FixtureRoute {
        path_contains: "/api/games/3498".into(),
        body: FixtureBody::Json(json!({
            "id": 3498,
            "name": "Canonical Game",
            "background_image": null,
            "released": "2013-09-17",
            "rating": 4
        })),
    }]);
    let game = client.game("3498").await.unwrap();
    assert_eq!(game.id, "3498");
    assert_eq!(game.title, "Canonical Game");
    assert_eq!(game.rating, Some(8.0));
    let calls = transport.calls();
    assert_eq!(calls[0].url, "https://api.rawg.io/api/games/3498");
    assert_eq!(calls[0].api_key, "test-rawg-key");
}

#[tokio::test]
async fn missing_key_is_not_configured_without_a_call() {
    let transport = FixtureTransport::new(vec![FixtureRoute {
        path_contains: "/api/games/3498".into(),
        body: FixtureBody::Json(json!({"id": 3498, "name": "Game"})),
    }]);
    let client = RawgClient::with_key(transport.clone(), None);
    let error = client.game("3498").await.unwrap_err();
    assert_eq!(error, RawgFailure::NotConfigured);
    assert!(transport.calls().is_empty());
}

#[tokio::test]
async fn malformed_body_is_unavailable() {
    let (client, _) = client(vec![FixtureRoute {
        path_contains: "/api/games?search=".into(),
        body: FixtureBody::Json(json!({"results": "nope"})),
    }]);
    let error = client.search("game", 1).await.unwrap_err();
    assert_eq!(error, RawgFailure::Unavailable);
}

#[tokio::test]
async fn adversarial_ids_are_rejected_before_a_call() {
    let (client, transport) = client(vec![]);
    for id in [
        "..",
        "1?key=x",
        "123,name:bar",
        "0",
        "007",
        "99999999999999999999",
    ] {
        let error = client.game(id).await.unwrap_err();
        assert_eq!(error, RawgFailure::Unavailable, "{id}");
    }
    assert!(transport.calls().is_empty());
}

#[test]
fn boundary_messages_name_the_problem() {
    use janus_v2::integrations::rawg::validate_id;
    assert_eq!(validate_id("  "), Err("Provider ID is required."));
    assert_eq!(
        validate_id("abc"),
        Err("Provider ID must be a positive decimal integer.")
    );
    assert_eq!(
        validate_id("99999999999999999999"),
        Err("Provider ID must be a safe integer.")
    );
    assert_eq!(validate_id("3498"), Ok("3498"));
    assert_eq!(validate_id(" 3498 "), Ok("3498"));
}
