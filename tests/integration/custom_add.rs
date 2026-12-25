use crate::common::seeded_memory_db;
use janus_v2::addition::{
    CustomItemAddition, CustomItemKind, InsertionIntent, WatchlistWriteResult, WriteFailure, add_custom_item,
};
use janus_v2::{ItemTitle, ReleaseDate, Watchlists};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};
use serde_json::json;

async fn query(database: &DatabaseConnection, sql: &str) -> Vec<sea_orm::QueryResult> {
    database.query_all_raw(Statement::from_sql_and_values(DbBackend::Sqlite, sql, vec![])).await.unwrap()
}

async fn execute(database: &DatabaseConnection, sql: &str) {
    database.execute_raw(Statement::from_sql_and_values(DbBackend::Sqlite, sql, vec![])).await.unwrap();
}

#[tokio::test]
async fn mcp_custom_items_persist_fields_unicode_and_distinct_ids() {
    let database = seeded_memory_db().await;
    let app = janus_v2::database_router(database.clone());
    let session = crate::common::mcp_session(&app, "custom-add").await;
    let payload = crate::common::result(
        crate::common::rpc(
            &app,
            json!({
                "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": {
                    "name": "add_custom_items_to_watchlists",
                    "arguments": {
                        "items": [
                            {"watchlistId": 42, "title": "Local Screening", "mediaType": "movie", "year": "2025", "releaseDate": "2025-02-03"},
                            {"watchlistId": 42, "title": "Local Screening", "mediaType": "movie", "year": "2025"},
                            {"watchlistId": 42, "title": "Pilot", "mediaType": "episode", "parentTitle": "Café 東京", "episode": "S01E01", "releaseDate": "2026-10-04"}
                        ]
                    }
                }
            }),
            Some(&session),
        )
        .await,
    )
    .await;
    let results = payload["structuredContent"]["results"].as_array().unwrap();
    assert!(results.len() == 3 && results.iter().all(|row| row["code"] == "added" && row["affectedCount"] == 1));
    let rows = query(
        &database,
        "SELECT tmdb_id, parent_id, episode, release_date FROM watchlist_items WHERE watchlist_id = 42 ORDER BY id ASC",
    )
    .await;
    assert_ne!(rows[0].try_get::<String>("", "tmdb_id").unwrap(), rows[1].try_get::<String>("", "tmdb_id").unwrap());
    assert_eq!(rows[0].try_get::<Option<String>>("", "release_date").unwrap(), Some("2025-02-03".into()));
    assert_eq!(
        rows[2].try_get::<Option<String>>("", "parent_id").unwrap(),
        Some("custom:caf%C3%A9%20%E6%9D%B1%E4%BA%AC".into())
    );
}

#[tokio::test]
async fn mcp_custom_batch_isolates_malformed_and_wrong_type_entries() {
    let database = seeded_memory_db().await;
    let app = janus_v2::database_router(database);
    let session = crate::common::mcp_session(&app, "custom-batch-isolate").await;
    let payload = crate::common::result(
        crate::common::rpc(
            &app,
            json!({
                "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": {
                    "name": "add_custom_items_to_watchlists",
                    "arguments": {
                        "items": [
                            {"watchlistId": 42, "title": "Valid Book", "mediaType": "book", "year": "2020"},
                            {"watchlistId": "bad", "title": "Wrong Watchlist Type", "mediaType": "game"},
                            123,
                            {"watchlistId": 42, "title": "Bad Date", "mediaType": "comic", "year": "20x5"}
                        ]
                    }
                }
            }),
            Some(&session),
        )
        .await,
    )
    .await;
    let results = payload["structuredContent"]["results"].as_array().unwrap();
    assert_eq!(
        (
            results[0]["code"].as_str(),
            results[1]["code"].as_str(),
            results[2]["code"].as_str(),
            results[3]["code"].as_str()
        ),
        (Some("added"), Some("validation_error"), Some("validation_error"), Some("validation_error"))
    );
}

#[tokio::test]
async fn custom_tv_checks_destination_before_unsupported() {
    let lists = Watchlists(seeded_memory_db().await);
    for (watchlist_id, expected) in [(999_999, "not_found"), (41, "insertion_choice_required"), (42, "unsupported")] {
        let result = add_custom_item(
            &lists,
            &CustomItemAddition {
                watchlist_id,
                title: ItemTitle::parse("TV").unwrap(),
                kind: CustomItemKind::UnsupportedTelevision,
                release_date: None,
                draft_id: None,
                insertion: None,
            },
        )
        .await;
        assert_eq!(result.code(), expected);
    }
}

#[tokio::test]
async fn stable_custom_id_deduplicates_without_advancing_timestamp() {
    let database = seeded_memory_db().await;
    let lists = Watchlists(database.clone());
    let addition = CustomItemAddition {
        watchlist_id: 42,
        title: ItemTitle::parse("Stable Custom").unwrap(),
        kind: CustomItemKind::Movie,
        release_date: Some(ReleaseDate::parse("2026-05-14").unwrap()),
        draft_id: Some("custom-11111111-1111-4111-8111-111111111111".into()),
        insertion: None,
    };
    assert_eq!(add_custom_item(&lists, &addition).await.code(), "added");
    execute(&database, "UPDATE watchlists SET last_item_added_at = '2020-01-01 00:00:00' WHERE id = 42").await;
    assert_eq!(
        add_custom_item(&lists, &addition).await,
        WatchlistWriteResult::Duplicate { message: "Already in watchlist".into() }
    );
    let stamp = query(&database, "SELECT last_item_added_at FROM watchlists WHERE id = 42").await;
    assert_eq!(
        stamp[0].try_get::<Option<String>>("", "last_item_added_at").unwrap(),
        Some("2020-01-01 00:00:00".into())
    );
}

#[tokio::test]
async fn custom_order_rollback_leaves_existing_ranks_and_timestamps_intact() {
    let database = seeded_memory_db().await;
    let lists = Watchlists(database.clone());
    let before_ranks: Vec<(i64, Option<i64>)> =
        query(&database, "SELECT id, custom_rank FROM watchlist_items WHERE watchlist_id = 41 ORDER BY id ASC")
            .await
            .into_iter()
            .map(|row| (row.try_get("", "id").unwrap(), row.try_get("", "custom_rank").unwrap()))
            .collect();
    let before_added: Option<String> = query(&database, "SELECT last_item_added_at FROM watchlists WHERE id = 41")
        .await[0]
        .try_get("", "last_item_added_at")
        .unwrap();
    execute(&database, "CREATE TRIGGER abort_custom_rank_update BEFORE UPDATE OF custom_rank ON watchlist_items BEGIN SELECT RAISE(ABORT, 'simulated failure'); END;").await;
    let result = add_custom_item(
        &lists,
        &CustomItemAddition {
            watchlist_id: 41,
            title: ItemTitle::parse("Rolled Back").unwrap(),
            kind: CustomItemKind::Movie,
            release_date: Some(ReleaseDate::parse("2026").unwrap()),
            draft_id: None,
            insertion: Some(InsertionIntent::Beginning),
        },
    )
    .await;
    assert!(matches!(result, WatchlistWriteResult::Failed { code: WriteFailure::InternalError, .. }));
    let after_ranks: Vec<(i64, Option<i64>)> =
        query(&database, "SELECT id, custom_rank FROM watchlist_items WHERE watchlist_id = 41 ORDER BY id ASC")
            .await
            .into_iter()
            .map(|row| (row.try_get("", "id").unwrap(), row.try_get("", "custom_rank").unwrap()))
            .collect();
    let after_added: Option<String> = query(&database, "SELECT last_item_added_at FROM watchlists WHERE id = 41").await
        [0]
    .try_get("", "last_item_added_at")
    .unwrap();
    assert_eq!((after_ranks, after_added), (before_ranks, before_added));
}
