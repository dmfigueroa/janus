use janus_v2::integrations::rawg::{
    FixtureBody, FixtureRoute, FixtureTransport, RawgCatalog, RawgClient, RawgFailure, validate_id,
};
use serde_json::json;

fn client(routes: Vec<FixtureRoute>) -> (RawgClient<FixtureTransport>, FixtureTransport) {
    let transport = FixtureTransport::new(routes);
    let client = RawgClient::with_key(transport.clone(), Some("test-rawg-key".into()));
    (client, transport)
}

#[tokio::test]
async fn search_and_details_map_fields_and_suppress_zero_rating() {
    let (client, transport) = client(vec![
        FixtureRoute {
            path_contains: "search=Grand".into(),
            body: FixtureBody::Json(json!({
                "count": 41,
                "results": [{"id": 3498, "name": "Grand Theft Auto V", "background_image": "https://media.rawg.io/gta.jpg", "released": "2013-09-17", "rating": 4.3}]
            })),
        },
        FixtureRoute {
            path_contains: "search=No".into(),
            body: FixtureBody::Json(json!({"count": 1, "results": [{"id": 1, "name": "No Rating", "rating": 0}]})),
        },
        FixtureRoute {
            path_contains: "/api/games/3498".into(),
            body: FixtureBody::Json(
                json!({"id": 3498, "name": "Canonical Game", "background_image": null, "released": "2013-09-17", "rating": 4}),
            ),
        },
    ]);
    let page = client.search("Grand Theft Auto V", 2).await.unwrap();
    assert_eq!(page.total_results, 41);
    let hit = &page.hits[0];
    assert_eq!((hit.id.as_str(), hit.title.as_str(), hit.rating), ("3498", "Grand Theft Auto V", Some(8.6)));
    assert_eq!(hit.poster.as_deref(), Some("https://media.rawg.io/gta.jpg"));
    assert!(transport.calls()[0].url.contains("page=2") && transport.calls()[0].url.contains("page_size=20"));

    let zero = client.search("No Rating", 1).await.unwrap();
    assert_eq!((zero.hits[0].rating, zero.hits[0].poster.as_deref(), zero.hits[0].year.as_deref()), (None, None, None));

    let game = client.game("3498").await.unwrap();
    assert_eq!((game.id.as_str(), game.title.as_str(), game.rating), ("3498", "Canonical Game", Some(8.0)));
    assert_eq!(transport.calls().last().unwrap().url, "https://api.rawg.io/api/games/3498");
}

#[tokio::test]
async fn missing_key_malformed_body_and_invalid_ids_are_rejected() {
    let unconfigured_transport = FixtureTransport::new(vec![]);
    let unconfigured = RawgClient::with_key(unconfigured_transport.clone(), None);
    assert_eq!(unconfigured.game("3498").await.unwrap_err(), RawgFailure::NotConfigured);
    assert!(unconfigured_transport.calls().is_empty());

    let (client, transport) = client(vec![FixtureRoute {
        path_contains: "/api/games?search=".into(),
        body: FixtureBody::Json(json!({"results": "nope"})),
    }]);
    assert_eq!(client.search("game", 1).await.unwrap_err(), RawgFailure::Unavailable);
    let before = transport.calls().len();
    for id in ["..", "1?key=x", "123,name:bar", "0", "007", "99999999999999999999"] {
        assert_eq!(client.game(id).await.unwrap_err(), RawgFailure::Unavailable, "{id}");
    }
    assert_eq!(transport.calls().len(), before);
    assert_eq!(validate_id("  "), Err("Provider ID is required."));
    assert_eq!(validate_id("abc"), Err("Provider ID must be a positive decimal integer."));
    assert_eq!(validate_id("99999999999999999999"), Err("Provider ID must be a safe integer."));
    assert_eq!(validate_id(" 3498 "), Ok("3498"));
}
