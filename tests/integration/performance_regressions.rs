use crate::common::{empty_memory_db, mcp_session, result, rpc};
use janus_v2::{Watchlists, database_router_with_providers};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use std::sync::Arc;

async fn explain_plan(database: &sea_orm::DatabaseConnection, sql: &str) -> Vec<String> {
    database
        .query_all_raw(Statement::from_string(DbBackend::Sqlite, format!("EXPLAIN QUERY PLAN {sql}")))
        .await
        .expect("explain query plan")
        .into_iter()
        .map(|row| row.try_get::<String>("", "detail").expect("detail column"))
        .collect()
}

#[tokio::test]
async fn expression_and_composite_indexes_eliminate_temp_btrees() {
    let database = empty_memory_db().await;

    let release_plan = explain_plan(
        &database,
        "SELECT id FROM watchlist_items WHERE watchlist_id = 1 \
         ORDER BY CASE WHEN release_date IS NULL OR release_date = '' THEN 1 ELSE 0 END ASC, release_date ASC, id ASC LIMIT 25",
    )
    .await;
    assert!(
        release_plan.iter().all(|line| !line.contains("TEMP B-TREE")),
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
        next_release_plan.iter().any(|line| line.contains("COVERING INDEX idx_watchlist_items_watched_release")),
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
        next_custom_plan.iter().any(|line| line.contains("COVERING INDEX idx_watchlist_items_watched_custom")),
        "next_unwatched_media_type(custom) should use covering index: {next_custom_plan:?}"
    );

    let parent_plan = explain_plan(
        &database,
        "SELECT tmdb_id FROM watchlist_items WHERE watchlist_id = 1 AND parent_id = 'tmdb:show-1' AND media_type = 'episode' AND source = 'tmdb'",
    )
    .await;
    assert!(
        parent_plan.iter().any(|line| line.contains("COVERING INDEX idx_watchlist_items_parent")),
        "parent lookup should use covering index: {parent_plan:?}"
    );
}

#[tokio::test]
async fn duplicate_episode_and_batch_episodes_avoid_redundant_tmdb_calls() {
    use janus_v2::integrations::{
        Providers,
        tmdb::{FixtureBody, FixtureRoute, FixtureTransport, TmdbClient},
    };
    use serde_json::json;

    let database = empty_memory_db().await;
    let lists = Watchlists(database.clone());
    database.execute_unprepared("INSERT INTO watchlists (id, name) VALUES (1, 'Shows')").await.expect("watchlist");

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
    let tmdb = Arc::new(TmdbClient::with_key(transport.clone(), Some("test-key".into())));
    let providers = Providers::tmdb_only(tmdb);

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
        payload["structuredContent"]["results"].as_array().map(Vec::len),
        Some(3),
        "unexpected payload: {payload}"
    );
    let calls_after_batch = transport.calls().len();
    assert_eq!(
        calls_after_batch, 2,
        "batch of 3 episodes should fetch show + season once (2 calls), got {calls_after_batch}"
    );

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
    assert_eq!(transport.calls().len(), 2, "duplicate episode add must make 0 additional TMDB HTTP calls");
}
