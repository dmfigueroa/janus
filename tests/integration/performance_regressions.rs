use crate::common::{Fixture, body, mcp_session, result, rpc};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use janus_v2::{
    FindDiscoveryRequest, GetDiscoveryRequest, ItemOrderMode, Watchlists, database_router,
    database_router_with_providers, open_database,
};
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};
use std::sync::Arc;
use std::time::Instant;
use tower::ServiceExt;

async fn explain_plan(database: &sea_orm::DatabaseConnection, sql: &str) -> Vec<String> {
    database
        .query_all_raw(Statement::from_string(
            DbBackend::Sqlite,
            format!("EXPLAIN QUERY PLAN {sql}"),
        ))
        .await
        .expect("explain query plan")
        .into_iter()
        .map(|row| row.try_get::<String>("", "detail").expect("detail column"))
        .collect()
}

async fn seed_large_dataset(database: &sea_orm::DatabaseConnection) -> (i64, i64, i64) {
    let transaction = database.begin().await.expect("begin seed");
    for list_index in 1..=40_i64 {
        let mode = if list_index % 2 == 0 {
            "custom"
        } else {
            "release"
        };
        transaction
            .execute_unprepared(&format!(
                "INSERT INTO watchlists (id, name, item_order_mode, created_at, last_watched_at) \
                 VALUES ({list_index}, 'List {list_index}', '{mode}', '2024-01-01 00:00:00', '2024-01-01 00:00:00')"
            ))
            .await
            .expect("insert watchlist");
        let item_count = if list_index <= 2 { 1_000_i64 } else { 100_i64 };
        let mut values = Vec::with_capacity(item_count as usize);
        for item_offset in 1..=item_count {
            let watched = i64::from(item_offset <= 30);
            let custom_rank = if mode == "custom" {
                item_offset.to_string()
            } else {
                "NULL".to_owned()
            };
            let year = 2000 + (item_offset % 25);
            let month = 1 + (item_offset % 12);
            let day = 1 + (item_offset % 28);
            values.push(format!(
                "({list_index}, 'ext-{list_index}-{item_offset}', 'tmdb', 'movie', \
                 'Title {list_index}-{item_offset}', 'tmdb:show-{list_index}', 'Show {list_index}', \
                 '20{year_short:02}-{month:02}-{day:02}', {custom_rank}, {watched})",
                year_short = year - 2000,
            ));
        }
        transaction
            .execute_unprepared(&format!(
                "INSERT INTO watchlist_items \
                 (watchlist_id, tmdb_id, source, media_type, title, parent_id, parent_title, release_date, custom_rank, is_watched) \
                 VALUES {}",
                values.join(",")
            ))
            .await
            .expect("insert items");
    }
    transaction
        .execute_unprepared(
            "INSERT INTO lineups (id, kind, system_key, name, enabled, rank) \
             VALUES (100, 'custom', NULL, 'Favorites', 1, 10)",
        )
        .await
        .expect("insert custom lineup");
    transaction
        .execute_unprepared(
            "INSERT INTO lineup_watchlists (lineup_id, watchlist_id) VALUES (100, 1), (100, 2), (100, 3)",
        )
        .await
        .expect("insert lineup memberships");
    transaction.commit().await.expect("commit seed");
    (1, 2, 100)
}

#[tokio::test]
async fn expression_and_composite_indexes_eliminate_temp_btrees() {
    let fixture = Fixture::empty();
    let database = open_database(&fixture.0).await.expect("open database");

    let release_plan = explain_plan(
        &database,
        "SELECT id FROM watchlist_items WHERE watchlist_id = 1 \
         ORDER BY CASE WHEN release_date IS NULL OR release_date = '' THEN 1 ELSE 0 END ASC, release_date ASC, id ASC LIMIT 25",
    )
    .await;
    assert!(
        release_plan
            .iter()
            .all(|line| !line.contains("TEMP B-TREE")),
        "release order should not use TEMP B-TREE: {release_plan:?}"
    );

    let custom_plan = explain_plan(
        &database,
        "SELECT id FROM watchlist_items WHERE watchlist_id = 2 \
         ORDER BY custom_rank IS NULL ASC, custom_rank ASC, \
         CASE WHEN release_date IS NULL OR release_date = '' THEN 1 ELSE 0 END ASC, release_date ASC, id ASC LIMIT 25",
    )
    .await;
    assert!(
        custom_plan.iter().all(|line| !line.contains("TEMP B-TREE")),
        "custom order should not use TEMP B-TREE: {custom_plan:?}"
    );

    let next_release_plan = explain_plan(
        &database,
        "SELECT media_type FROM watchlist_items WHERE watchlist_id = 1 AND is_watched = 0 \
         ORDER BY CASE WHEN release_date IS NULL OR release_date = '' THEN 1 ELSE 0 END ASC, release_date ASC, id ASC LIMIT 1",
    )
    .await;
    assert!(
        next_release_plan
            .iter()
            .any(|line| line.contains("COVERING INDEX idx_watchlist_items_watched_release")),
        "next_unwatched_media_type(release) should use covering index: {next_release_plan:?}"
    );

    let next_custom_plan = explain_plan(
        &database,
        "SELECT media_type FROM watchlist_items WHERE watchlist_id = 2 AND is_watched = 0 \
         ORDER BY custom_rank IS NULL ASC, custom_rank ASC, \
         CASE WHEN release_date IS NULL OR release_date = '' THEN 1 ELSE 0 END ASC, release_date ASC, id ASC LIMIT 1",
    )
    .await;
    assert!(
        next_custom_plan
            .iter()
            .any(|line| line.contains("COVERING INDEX idx_watchlist_items_watched_custom")),
        "next_unwatched_media_type(custom) should use covering index: {next_custom_plan:?}"
    );

    let parent_plan = explain_plan(
        &database,
        "SELECT tmdb_id FROM watchlist_items WHERE watchlist_id = 1 AND parent_id = 'tmdb:show-1' AND media_type = 'episode' AND source = 'tmdb'",
    )
    .await;
    assert!(
        parent_plan
            .iter()
            .any(|line| line.contains("COVERING INDEX idx_watchlist_items_parent")),
        "parent lookup should use covering index: {parent_plan:?}"
    );
}

#[tokio::test]
async fn endpoints_and_writes_stay_fast_on_large_dataset() {
    let fixture = Fixture::empty();
    let database = open_database(&fixture.0).await.expect("open database");
    let (release_list_id, custom_list_id, lineup_id) = seed_large_dataset(&database).await;
    let lists = Watchlists(database.clone());
    let app = database_router(database.clone());

    let routes = [
        ("GET /", "/".to_owned()),
        ("GET /watchlists", "/watchlists".to_owned()),
        ("GET /rotations", "/rotations".to_owned()),
        ("GET /rotations/new", "/rotations/new".to_owned()),
        (
            "GET /rotations/custom/{id}",
            format!("/rotations/custom/{lineup_id}"),
        ),
        (
            "GET /rotations/custom/{id}/edit",
            format!("/rotations/custom/{lineup_id}/edit"),
        ),
        (
            "GET /rotations/custom/{id}/delete",
            format!("/rotations/custom/{lineup_id}/delete"),
        ),
        (
            "GET /watchlists/merge",
            format!("/watchlists/merge?ids={release_list_id}&ids={custom_list_id}"),
        ),
        (
            "GET /search/detail",
            "/search/detail?provider=tmdb&providerId=1&mediaType=movie&title=Matrix".to_owned(),
        ),
        (
            "GET /watchlists/{id}/menu",
            format!("/watchlists/{release_list_id}/menu?surface=browse"),
        ),
        (
            "GET /watchlists/{id}",
            format!("/watchlists/{release_list_id}"),
        ),
        (
            "GET /watchlists/{id}/watched-run",
            format!("/watchlists/{release_list_id}/watched-run?start=1"),
        ),
    ];

    for (label, uri) in routes {
        let started = Instant::now();
        let response = app
            .clone()
            .oneshot(Request::builder().uri(&uri).body(Body::empty()).unwrap())
            .await
            .expect("request");
        let status = response.status();
        let _ = body(response).await;
        let elapsed = started.elapsed();
        assert_eq!(status, StatusCode::OK, "{label} failed");
        eprintln!(
            "[perf] {label:<36} -> {:>6.2} ms",
            elapsed.as_secs_f64() * 1000.0
        );
    }

    let started = Instant::now();
    let page = lists
        .get_page(GetDiscoveryRequest {
            watchlist_id: Some(release_list_id),
            page_size: Some(25),
            cursor: None,
            result_view: Some("items".to_owned()),
        })
        .await
        .expect("get_page");
    eprintln!(
        "[perf] {:<36} -> {:>6.2} ms",
        "MCP get_watchlist (1000 items, p=25)",
        started.elapsed().as_secs_f64() * 1000.0
    );
    assert!(page.order_token().is_some());

    let started = Instant::now();
    let found = lists
        .find_page(FindDiscoveryRequest {
            watchlist_id: Some(release_list_id),
            watchlist_item_id: Some(500),
            ..Default::default()
        })
        .await
        .expect("find_page exact");
    eprintln!(
        "[perf] {:<36} -> {:>6.2} ms",
        "MCP find_watchlist_items (exact PK)",
        started.elapsed().as_secs_f64() * 1000.0
    );
    assert!(matches!(
        found.results(),
        janus_v2::ItemResults::Items(items) if items.len() == 1 && items[0].id == 500
    ));

    let started = Instant::now();
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/watchlists/{release_list_id}"))
                .header("accept", "application/json")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"itemOrderMode":"custom"}"#))
                .unwrap(),
        )
        .await
        .expect("backfill request");
    let elapsed = started.elapsed();
    assert_eq!(response.status(), StatusCode::OK);
    eprintln!(
        "[perf] {:<36} -> {:>6.2} ms",
        "POST /watchlists/{id} Release->Custom (1000 items)",
        elapsed.as_secs_f64() * 1000.0
    );

    let updated = lists
        .record(release_list_id)
        .await
        .expect("record")
        .expect("present");
    assert_eq!(updated.item_order_mode, ItemOrderMode::Custom);
}

#[tokio::test]
async fn duplicate_episode_and_batch_episodes_avoid_redundant_tmdb_calls() {
    use janus_v2::integrations::{
        Providers,
        tmdb::{FixtureBody, FixtureRoute, FixtureTransport, TmdbClient},
    };
    use serde_json::json;

    let fixture = Fixture::empty();
    let database = open_database(&fixture.0).await.expect("open database");
    let lists = Watchlists(database.clone());
    database
        .execute_unprepared("INSERT INTO watchlists (id, name) VALUES (1, 'Shows')")
        .await
        .expect("watchlist");

    let transport = FixtureTransport::new(vec![
        FixtureRoute {
            path_contains: "/tv/77/season/1".into(),
            body: FixtureBody::Json(json!({
                "episodes": [
                    { "id": 7701, "name": "Kassa", "season_number": 1, "episode_number": 1, "air_date": "2022-09-21", "vote_average": 8.0, "runtime": 40 },
                    { "id": 7702, "name": "That Would Be Me", "season_number": 1, "episode_number": 2, "air_date": "2022-09-21", "vote_average": 8.1, "runtime": 38 },
                    { "id": 7703, "name": "Reckoning", "season_number": 1, "episode_number": 3, "air_date": "2022-09-21", "vote_average": 8.8, "runtime": 42 }
                ]
            })),
        },
        FixtureRoute {
            path_contains: "/tv/77".into(),
            body: FixtureBody::Json(json!({
                "id": 77,
                "name": "Andor",
                "poster_path": "/andor.jpg",
                "seasons": [{ "season_number": 1 }]
            })),
        },
    ]);
    let tmdb = Arc::new(TmdbClient::with_key(
        transport.clone(),
        Some("test-key".into()),
    ));
    let providers = Providers::tmdb_only(tmdb);

    // Call MCP add_media_to_watchlists with 3 episodes of show 77 in one batch.
    let app = database_router_with_providers(database.clone(), providers.clone());
    let session = mcp_session(&app, "perf-tmdb-cache").await;
    let payload = result(
        rpc(
            &app,
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "add_media_to_watchlists",
                    "arguments": {
                        "additions": [
                            { "watchlistId": 1, "provider": "tmdb", "providerId": "7701", "mediaType": "episode", "parent": { "provider": "tmdb", "providerId": "77", "mediaType": "tv", "title": "Andor" } },
                            { "watchlistId": 1, "provider": "tmdb", "providerId": "7702", "mediaType": "episode", "parent": { "provider": "tmdb", "providerId": "77", "mediaType": "tv", "title": "Andor" } },
                            { "watchlistId": 1, "provider": "tmdb", "providerId": "7703", "mediaType": "episode", "parent": { "provider": "tmdb", "providerId": "77", "mediaType": "tv", "title": "Andor" } }
                        ]
                    }
                }
            }),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(
        payload["structuredContent"]["results"]
            .as_array()
            .map(Vec::len),
        Some(3),
        "unexpected payload: {payload}"
    );
    let calls_after_batch = transport.calls().len();
    assert_eq!(
        calls_after_batch, 2,
        "batch of 3 episodes should fetch show + season once (2 calls), got {calls_after_batch}"
    );

    // Adding an already-present episode again makes 0 TMDB calls.
    let dup = janus_v2::addition::add_provider_media(
        &lists,
        &providers,
        &janus_v2::addition::MediaAddition::Episode {
            watchlist_id: 1,
            episode_id: 7701,
            show_id: 77,
            show_title: Some("Andor".into()),
            insertion: None,
        },
    )
    .await;
    assert_eq!(dup.code(), "duplicate");
    assert_eq!(
        transport.calls().len(),
        2,
        "duplicate episode add must make 0 additional TMDB HTTP calls"
    );
}
