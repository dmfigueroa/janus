use crate::common::seeded_memory_db;
use http_body_util::BodyExt;
use janus_v2::Watchlists;
use janus_v2::addition::{MediaAddition, add_provider_media};
use janus_v2::integrations::Providers;
use janus_v2::integrations::tmdb::{FixtureBody, FixtureRoute, FixtureTransport, TmdbClient};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};
use serde_json::{Value, json};
use std::sync::Arc;

fn show(name: Option<&str>, seasons: &[i64], poster: Option<&str>) -> Value {
    json!({"name": name, "poster_path": poster, "seasons": seasons.iter().map(|season| json!({"season_number": season})).collect::<Vec<_>>()})
}

fn episode(id: u64, name: &str, season: i64, number: i64, still: Option<&str>, vote: f64, runtime: i64) -> Value {
    json!({"id": id, "name": name, "season_number": season, "episode_number": number, "still_path": still, "air_date": "2024-01-01", "vote_average": vote, "runtime": runtime})
}

fn season(episodes: Vec<Value>) -> Value {
    json!({ "episodes": episodes })
}

fn routes() -> Vec<FixtureRoute> {
    let mut routes = vec![
        FixtureRoute {
            path_contains: "/tv/1399/season/1".into(),
            body: FixtureBody::Json(season(vec![
                episode(1001, "Pilot", 1, 1, Some("/pilot.jpg"), 7.2, 42),
                episode(1002, "Second Wave", 1, 2, None, 7.8, 44),
            ])),
        },
        FixtureRoute {
            path_contains: "/tv/1399/season/2".into(),
            body: FixtureBody::Json(season(vec![episode(2001, "Later Season", 2, 1, Some("/later.jpg"), 8.0, 40)])),
        },
        FixtureRoute {
            path_contains: "/tv/1399".into(),
            body: FixtureBody::Json(show(Some("Canonical Show"), &[0, 1, 2], Some("/show.jpg"))),
        },
        FixtureRoute {
            path_contains: "/tv/43".into(),
            body: FixtureBody::Json(show(Some("Specials Only"), &[0], None)),
        },
        FixtureRoute { path_contains: "/tv/44".into(), body: FixtureBody::Json(json!({"invalid": true})) },
        FixtureRoute { path_contains: "/tv/45/season/2".into(), body: FixtureBody::Json(json!({"invalid": true})) },
        FixtureRoute {
            path_contains: "/tv/45/season/1".into(),
            body: FixtureBody::Json(season(vec![episode(4501, "Kept", 1, 1, None, 1.0, 20)])),
        },
        FixtureRoute {
            path_contains: "/tv/45".into(),
            body: FixtureBody::Json(show(Some("Broken Season"), &[1, 2], None)),
        },
        FixtureRoute {
            path_contains: "/movie/550".into(),
            body: FixtureBody::Json(
                json!({"title": "Partial Success", "poster_path": null, "release_date": "2024-02-03", "vote_average": 8.7, "runtime": 100}),
            ),
        },
        FixtureRoute {
            path_contains: "/tv/46/season/1".into(),
            body: FixtureBody::Json(season(vec![episode(4601, "Fallback", 1, 1, None, 1.0, 10)])),
        },
        FixtureRoute { path_contains: "/tv/46".into(), body: FixtureBody::Json(show(None, &[1], None)) },
        FixtureRoute {
            path_contains: "/tv/47/season/1".into(),
            body: FixtureBody::Json(season(vec![episode(4701, "Nameless", 1, 1, None, 1.0, 10)])),
        },
        FixtureRoute { path_contains: "/tv/47".into(), body: FixtureBody::Json(show(None, &[1], None)) },
    ];
    for season_number in 1_i64..=6 {
        routes.push(FixtureRoute {
            path_contains: format!("/tv/60/season/{season_number}"),
            body: FixtureBody::Json(season(vec![episode(
                6000 + season_number as u64,
                &format!("Season {season_number}"),
                season_number,
                1,
                None,
                1.0,
                10,
            )])),
        });
    }
    routes.push(FixtureRoute {
        path_contains: "/tv/60".into(),
        body: FixtureBody::Json(show(Some("Ordered"), &[0, 1, 2, 3, 4, 5, 6], None)),
    });
    routes
}

struct Harness {
    database: DatabaseConnection,
    transport: FixtureTransport,
    catalog: Arc<TmdbClient<FixtureTransport>>,
    app: axum::Router,
    session: String,
}

impl Harness {
    async fn new(api_key: Option<String>) -> Self {
        let transport = FixtureTransport::new(routes());
        let database = seeded_memory_db().await;
        let catalog = Arc::new(TmdbClient::with_key(transport.clone(), api_key));
        let app = janus_v2::database_router_with(database.clone(), catalog.clone());
        let session = crate::common::mcp_session(&app, "media-tv-test").await;
        Self { database, transport, catalog, app, session }
    }
}

async fn call(app: &axum::Router, session: &str, id: i64, arguments: Value) -> Value {
    let response = crate::common::rpc(
        app,
        json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": "add_media_to_watchlists", "arguments": arguments}}),
        Some(session),
    )
    .await;
    let payload: Value = serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    payload["result"]["structuredContent"].clone()
}

async fn ids(database: &DatabaseConnection, watchlist_id: i64) -> Vec<String> {
    database.query_all_raw(Statement::from_sql_and_values(DbBackend::Sqlite, "SELECT tmdb_id FROM watchlist_items WHERE watchlist_id = ? AND parent_id LIKE 'tmdb:%' ORDER BY custom_rank, id", vec![watchlist_id.into()])).await.unwrap().iter().map(|row| row.try_get::<String>("", "tmdb_id").unwrap()).collect()
}

#[tokio::test]
async fn media_tv_custom_order_gates_and_rejects_invalid_reference() {
    let harness = Harness::new(Some("test-tmdb-key".into())).await;
    assert_eq!(
        call(
            &harness.app,
            &harness.session,
            3,
            json!({"additions": [{"watchlistId": 41, "provider": "tmdb", "providerId": "1399", "mediaType": "tv"}]})
        )
        .await["results"][0]["code"],
        "insertion_choice_required"
    );
    assert!(harness.transport.calls().is_empty());
    let invalid = call(&harness.app, &harness.session, 4, json!({"additions": [{"watchlistId": 41, "provider": "tmdb", "providerId": "1399", "mediaType": "tv", "insertionPosition": "before", "referenceItemId": 999}]})).await;
    assert_eq!(invalid["results"][0]["code"], "invalid_reference");
    assert!(ids(&harness.database, 41).await.is_empty());
    assert!(!harness.transport.calls().iter().any(|call| call.url.contains("/season/0")));
}

#[tokio::test]
async fn media_tv_episode_add_metadata_duplicate_and_not_found() {
    let harness = Harness::new(Some("test-tmdb-key".into())).await;
    let episode = call(&harness.app, &harness.session, 5, json!({"additions": [{"watchlistId": 42, "provider": "tmdb", "providerId": "1002", "mediaType": "episode", "parent": {"providerId": "tmdb:1399", "title": "Caller Title"}}]})).await;
    assert_eq!(
        (episode["results"][0]["code"].as_str(), episode["results"][0]["affectedCount"].as_i64()),
        (Some("added"), Some(1))
    );
    let dup = call(&harness.app, &harness.session, 6, json!({"additions": [{"watchlistId": 42, "provider": "tmdb", "providerId": "1002", "mediaType": "episode", "parent": {"providerId": "1399"}}]})).await;
    assert_eq!(dup["results"][0]["code"], "duplicate");
    let missing = call(&harness.app, &harness.session, 7, json!({"additions": [{"watchlistId": 42, "provider": "tmdb", "providerId": "9999", "mediaType": "episode", "parent": {"providerId": "1399"}}]})).await;
    assert_eq!(missing["results"][0]["code"], "not_found");
}

#[tokio::test]
async fn media_tv_show_expand_new_and_no_new_episodes() {
    let harness = Harness::new(Some("test-tmdb-key".into())).await;
    let _ = call(&harness.app, &harness.session, 5, json!({"additions": [{"watchlistId": 42, "provider": "tmdb", "providerId": "1002", "mediaType": "episode", "parent": {"providerId": "tmdb:1399"}}]})).await;
    let expanded = call(
        &harness.app,
        &harness.session,
        8,
        json!({"additions": [{"watchlistId": 42, "provider": "tmdb", "providerId": "1399", "mediaType": "tv"}]}),
    )
    .await;
    assert_eq!(
        (expanded["results"][0]["code"].as_str(), expanded["results"][0]["affectedCount"].as_i64()),
        (Some("added"), Some(2))
    );
    assert_eq!(ids(&harness.database, 42).await, vec!["1002", "1001", "2001"]);
    let again = call(
        &harness.app,
        &harness.session,
        9,
        json!({"additions": [{"watchlistId": 42, "provider": "tmdb", "providerId": "1399", "mediaType": "tv"}]}),
    )
    .await;
    assert_eq!(again["results"][0]["code"], "no_new_items");
}

#[tokio::test]
async fn media_tv_custom_order_end_renumbers() {
    let harness = Harness::new(Some("test-tmdb-key".into())).await;
    let ordered = call(&harness.app, &harness.session, 10, json!({"additions": [{"watchlistId": 41, "provider": "tmdb", "providerId": "60", "mediaType": "tv", "insertionPosition": "end"}]})).await;
    assert_eq!(ordered["results"][0]["affectedCount"], 6);
    let ordered_ids: Vec<String> = harness
        .database
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT tmdb_id FROM watchlist_items WHERE watchlist_id = 41 ORDER BY custom_rank",
            vec![],
        ))
        .await
        .unwrap()
        .iter()
        .map(|row| row.try_get("", "tmdb_id").unwrap())
        .collect();
    assert_eq!(ordered_ids, vec!["ep-2", "ep-1", "book-1", "6001", "6002", "6003", "6004", "6005", "6006"]);
}

#[tokio::test]
async fn media_tv_specials_only_and_broken_show_skip_season_calls() {
    let harness = Harness::new(Some("test-tmdb-key".into())).await;
    let specials = call(
        &harness.app,
        &harness.session,
        11,
        json!({"additions": [{"watchlistId": 42, "provider": "tmdb", "providerId": "43", "mediaType": "tv"}]}),
    )
    .await;
    assert_eq!(specials["results"][0]["code"], "no_new_items");
    assert!(!harness.transport.calls().iter().any(|call| call.url.contains("/tv/43/season")));
    let broken = call(
        &harness.app,
        &harness.session,
        12,
        json!({"additions": [{"watchlistId": 42, "provider": "tmdb", "providerId": "44", "mediaType": "tv"}]}),
    )
    .await;
    assert_eq!(broken["results"][0]["code"], "provider_unavailable");
    assert!(!harness.transport.calls().iter().any(|call| call.url.contains("/tv/44/season")));
}

#[tokio::test]
async fn media_tv_batch_failure_isolates_movie_and_missing_key_skips_calls() {
    let harness = Harness::new(Some("test-tmdb-key".into())).await;
    let batch = call(&harness.app, &harness.session, 13, json!({"additions": [{"watchlistId": 42, "provider": "tmdb", "providerId": "45", "mediaType": "tv"}, {"watchlistId": 42, "provider": "tmdb", "providerId": "550", "mediaType": "movie"}]})).await;
    assert_eq!(
        (batch["results"][0]["code"].as_str(), batch["results"][1]["code"].as_str()),
        (Some("provider_unavailable"), Some("added"))
    );
    assert!(ids(&harness.database, 42).await.iter().all(|id| id != "4501"));

    let unconfigured = Harness::new(None).await;
    assert_eq!(
        call(
            &unconfigured.app,
            &unconfigured.session,
            3,
            json!({"additions": [{"watchlistId": 42, "provider": "tmdb", "providerId": "1399", "mediaType": "tv"}]})
        )
        .await["results"][0]["code"],
        "provider_not_configured"
    );
    assert!(unconfigured.transport.calls().is_empty());
}

#[tokio::test]
async fn media_tv_direct_add_fallback_parent_titles() {
    let harness = Harness::new(Some("test-tmdb-key".into())).await;
    let lists = Watchlists(harness.database.clone());
    let providers = Providers::tmdb_only(harness.catalog.clone());
    assert_eq!(
        add_provider_media(
            &lists,
            &providers,
            &MediaAddition::Television { watchlist_id: 42, show_id: 46, title: "Search Title".into(), insertion: None }
        )
        .await
        .code(),
        "added"
    );
    assert_eq!(
        harness
            .database
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Sqlite,
                "SELECT parent_title FROM watchlist_items WHERE tmdb_id = '4601'",
                vec![]
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get::<String>("", "parent_title")
            .unwrap(),
        "Search Title"
    );
    assert_eq!(
        add_provider_media(
            &lists,
            &providers,
            &MediaAddition::Episode {
                watchlist_id: 42,
                episode_id: 4701,
                show_id: 47,
                show_title: None,
                insertion: None
            }
        )
        .await
        .code(),
        "added"
    );
    assert_eq!(
        harness
            .database
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Sqlite,
                "SELECT parent_title FROM watchlist_items WHERE tmdb_id = '4701'",
                vec![]
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get::<String>("", "parent_title")
            .unwrap(),
        "Unknown Show"
    );
}
