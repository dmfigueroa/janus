use crate::common;

use common::Fixture;
use sea_orm::{ConnectOptions, ConnectionTrait, Database, DatabaseConnection};

async fn baseline() -> (Fixture, DatabaseConnection) {
    let fixture = Fixture::empty();
    let path = fixture.0.clone();
    let mut options = ConnectOptions::new("sqlite::memory:");
    options
        .max_connections(1)
        .min_connections(1)
        .map_sqlx_sqlite_opts(move |options| {
            options
                .filename(&path)
                .in_memory(false)
                .create_if_missing(true)
                .foreign_keys(true)
        });
    let database = Database::connect(options).await.unwrap();
    database
        .execute_unprepared(include_str!("../../src/database/baseline.sql"))
        .await
        .unwrap();
    database
        .execute_unprepared(
            "INSERT INTO watchlists (id, name) VALUES (41, 'Preserved');
         INSERT INTO lineups (id, kind, name, rank) VALUES (8, 'custom', 'My lineup', 0);
         INSERT INTO watchlist_items (id, watchlist_id, tmdb_id, media_type, title, authors)
         VALUES (101, 41, 'custom:1', 'book', 'Title', '[\"Author\"]');
         INSERT INTO lineup_watchlists VALUES (8, 41);",
        )
        .await
        .unwrap();
    (fixture, database)
}

async fn scalar(database: &DatabaseConnection, sql: &str) -> i64 {
    database
        .query_one_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Sqlite,
            sql,
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get_by_index(0)
        .unwrap()
}

#[tokio::test]
async fn migration_preserves_rows_defaults_indexes_sequences_and_cascades() {
    let (fixture, database) = baseline().await;
    database.execute_unprepared("INSERT INTO watchlists (id, name) VALUES (900, 'Deleted'); DELETE FROM watchlists WHERE id = 900;").await.unwrap();
    janus_v2::open_database(&fixture.0).await.unwrap();
    janus_v2::open_database(&fixture.0).await.unwrap();
    assert_eq!(
        scalar(
            &database,
            "SELECT count(*) FROM watchlist_items WHERE id = 101 AND authors = '[\"Author\"]'"
        )
        .await,
        1
    );
    assert_eq!(
        scalar(&database, "SELECT count(*) FROM lineup_watchlists").await,
        1
    );
    database
        .execute_unprepared("INSERT INTO watchlists (name) VALUES ('New')")
        .await
        .unwrap();
    assert_eq!(scalar(&database, "SELECT id FROM watchlists WHERE name = 'New' AND item_order_mode = 'release' AND created_at IS NOT NULL").await, 901);
    assert!(
        database
            .execute_unprepared("INSERT INTO lineup_watchlists VALUES (8, 41)")
            .await
            .is_err()
    );
    assert!(database.execute_unprepared("INSERT INTO watchlist_items (watchlist_id, tmdb_id, media_type, title) VALUES (41, 'custom:1', 'book', 'Duplicate')").await.is_err());
    database
        .execute_unprepared("DELETE FROM watchlists WHERE id = 41")
        .await
        .unwrap();
    assert_eq!(
        scalar(&database, "SELECT count(*) FROM watchlist_items").await,
        0
    );
    assert_eq!(
        scalar(&database, "SELECT count(*) FROM lineup_watchlists").await,
        0
    );
}

#[tokio::test]
async fn constraints_reject_invalid_updates_and_inserts_after_migration() {
    let (fixture, database) = baseline().await;
    janus_v2::open_database(&fixture.0).await.unwrap();
    for sql in [
        "UPDATE watchlists SET id = 0 WHERE id = 41",
        "UPDATE watchlists SET item_order_mode = 'unknown'",
        "UPDATE watchlists SET name = x'FF'",
        "UPDATE watchlists SET created_at = x'FF'",
        "UPDATE watchlists SET updated_at = x'FF'",
        "UPDATE watchlists SET rotation_entry_position = x'FF'",
        "UPDATE watchlist_items SET media_type = 'unknown'",
        "UPDATE watchlist_items SET is_watched = 2",
        "UPDATE watchlist_items SET title = x'FF'",
        "UPDATE watchlist_items SET authors = '[1]'",
        "UPDATE watchlist_items SET authors = '{}'",
        "UPDATE watchlist_items SET authors = 'broken'",
        "UPDATE watchlist_items SET authors = '[null]'",
        "UPDATE watchlist_items SET authors = '[[\"nested\"]]'",
        "UPDATE lineups SET kind = 'unknown'",
        "UPDATE lineups SET kind = 'system', system_key = NULL",
        "UPDATE lineups SET system_key = 'movie'",
        "UPDATE lineups SET enabled = 2",
        "UPDATE lineups SET rank = 'invalid'",
        "INSERT INTO watchlists (name, item_order_mode) VALUES ('Invalid', 'unknown')",
        "INSERT INTO watchlist_items (watchlist_id, tmdb_id, media_type, title, authors) VALUES (41, 'bad', 'book', 'Bad', '[false]')",
        "INSERT INTO watchlist_items (watchlist_id, tmdb_id, media_type, title) VALUES (999, 'bad', 'book', 'Orphan')",
        "INSERT INTO lineup_watchlists VALUES (999, 41)",
    ] {
        assert!(
            database.execute_unprepared(sql).await.is_err(),
            "accepted: {sql}"
        );
    }
    for authors in ["NULL", "'[]'", "'[\"Écrivain\",\"Author\"]'"] {
        database
            .execute_unprepared(&format!("UPDATE watchlist_items SET authors = {authors}"))
            .await
            .unwrap();
    }
    database
        .execute_unprepared("UPDATE lineups SET kind = 'system', system_key = 'movie'")
        .await
        .unwrap();
}

#[tokio::test]
async fn invalid_existing_rows_roll_back_the_entire_constraint_migration() {
    for mutation in [
        "UPDATE watchlist_items SET is_watched = 2",
        "UPDATE watchlist_items SET authors = '[1]'",
        "UPDATE lineups SET kind = 'system'",
        "PRAGMA foreign_keys = OFF; INSERT INTO lineup_watchlists VALUES (999, 41); PRAGMA foreign_keys = ON;",
        "PRAGMA foreign_keys = OFF; INSERT INTO lineup_watchlists VALUES (8, 999); PRAGMA foreign_keys = ON;",
        "PRAGMA foreign_keys = OFF; UPDATE watchlist_items SET watchlist_id = 999; PRAGMA foreign_keys = ON;",
    ] {
        let (fixture, database) = baseline().await;
        database.execute_unprepared(mutation).await.unwrap();
        assert!(
            janus_v2::open_database(&fixture.0).await.is_err(),
            "accepted: {mutation}"
        );
        assert_eq!(
            scalar(&database, "SELECT count(*) FROM watchlists WHERE id = 41").await,
            1
        );
        assert_eq!(
            scalar(
                &database,
                "SELECT count(*) FROM watchlist_items WHERE id = 101"
            )
            .await,
            1
        );
        assert_eq!(scalar(&database, "SELECT count(*) FROM sqlite_schema WHERE name LIKE 'constrained_%' OR type = 'trigger'").await, 0);
        assert_eq!(
            scalar(&database, "SELECT count(*) FROM seaql_migrations").await,
            1
        );
    }
}

#[tokio::test]
async fn upgraded_database_leaves_rotation_entry_position_null_and_accepts_text_or_null() {
    let (fixture, database) = baseline().await;
    database
        .execute_unprepared(
            "UPDATE watchlists SET last_watched_at = strftime('%Y-%m-%d %H:%M:%f', 'now') WHERE id = 41",
        )
        .await
        .unwrap();

    let upgraded = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = janus_v2::Watchlists(upgraded);
    let record = lists.record(41).await.unwrap().unwrap();
    assert_eq!(record.rotation_entry_position, None);
    assert!(record.last_watched_at.is_some());

    database
        .execute_unprepared(
            "UPDATE watchlists SET rotation_entry_position = '2026-01-01 00:00:00.000' WHERE id = 41",
        )
        .await
        .unwrap();
    assert_eq!(
        lists
            .record(41)
            .await
            .unwrap()
            .unwrap()
            .rotation_entry_position
            .as_deref(),
        Some("2026-01-01 00:00:00.000")
    );

    database
        .execute_unprepared("UPDATE watchlists SET rotation_entry_position = NULL WHERE id = 41")
        .await
        .unwrap();
    assert_eq!(
        lists
            .record(41)
            .await
            .unwrap()
            .unwrap()
            .rotation_entry_position,
        None
    );
}
