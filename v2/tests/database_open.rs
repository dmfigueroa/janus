mod common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{Fixture, SqliteLock, body, change_v1};
use tower::ServiceExt;

#[tokio::test]
async fn missing_database_is_created_and_baselined() {
    let fixture = Fixture::empty();
    assert!(!fixture.0.exists());
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    assert!(fixture.0.is_file());
    database.close().await.unwrap();
}

#[tokio::test]
async fn incompatible_database_is_rejected_without_modification() {
    let fixture = Fixture::empty();
    std::fs::write(&fixture.0, b"not a SQLite database").unwrap();
    assert!(janus_v2::open_database(&fixture.0).await.is_err());
    assert_eq!(std::fs::read(&fixture.0).unwrap(), b"not a SQLite database");
}

#[tokio::test]
async fn incompatible_schema_is_rejected_without_modification() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "incompatible");
    let before = std::fs::read(&fixture.0).unwrap();
    let error = janus_v2::open_database(&fixture.0)
        .await
        .expect_err("unexpected column must fail schema validation");
    let message = error.to_string();
    assert!(
        message.contains("Incompatible v1 schema")
            && message.contains("watchlists")
            && message.contains("expected")
            && message.contains("got"),
        "schema mismatch must name the table and report expected vs actual: {message}"
    );
    assert_eq!(before, std::fs::read(&fixture.0).unwrap());
}

#[tokio::test]
async fn existing_wal_database_remains_readable() {
    let wal = Fixture::v1().await;
    change_v1(&wal, "wal");
    let database = janus_v2::open_database(&wal.0).await.unwrap();
    let app = janus_v2::database_router(database);
    assert_eq!(
        app.oneshot(
            Request::builder()
                .uri("/watchlists/41")
                .body(Body::empty())
                .unwrap()
        )
        .await
        .unwrap()
        .status(),
        StatusCode::OK
    );
    assert_eq!(std::fs::read(&wal.0).unwrap()[18], 2);
}

#[tokio::test]
async fn missing_database_path_is_created_before_migrate() {
    let fixture = Fixture::empty();
    let parent = fixture.0.parent().unwrap().join("janus-missing-parent");
    let path = parent.join("nested.sqlite");
    assert!(!parent.exists());
    let database = janus_v2::open_database(&path).await.unwrap();
    assert!(path.is_file());
    database.close().await.unwrap();
    let _ = std::fs::remove_dir_all(parent);
}

#[tokio::test]
async fn reads_refresh_progress_after_v1_mutate_without_restart() {
    let fixture = Fixture::v1().await;
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());
    let read = || {
        Request::builder()
            .uri("/watchlists/41")
            .body(Body::empty())
            .unwrap()
    };
    assert!(
        body(app.clone().oneshot(read()).await.unwrap())
            .await
            .contains("1/3 Watched")
    );
    change_v1(&fixture, "mutate");
    assert!(
        body(app.oneshot(read()).await.unwrap())
            .await
            .contains("2/3 Watched")
    );
}

#[tokio::test]
async fn reads_refresh_release_order_and_year_headings_after_v1_write() {
    let fixture = Fixture::v1().await;
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());
    change_v1(&fixture, "release");
    let released = body(
        app.oneshot(
            Request::builder()
                .uri("/watchlists/41")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(
        released.find("data-item-id=\"101\"").unwrap()
            < released.find("data-item-id=\"102\"").unwrap()
    );
    assert!(released.contains("<h2>2020</h2>"));
    assert!(released.contains("<h2>TBA</h2>"));
}

#[tokio::test]
async fn exclusive_v1_lock_fails_within_the_configured_startup_bound() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "rollback-journal");
    let lock = SqliteLock::acquire(&fixture.0, "exclusive");
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(8),
        janus_v2::open_database(&fixture.0),
    )
    .await;
    lock.release();
    assert!(
        result
            .expect("startup lock handling must be bounded")
            .is_err()
    );
}

#[tokio::test]
async fn open_database_enforces_shared_sqlite_pragmas() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();

    let foreign_keys = database
        .query_one_raw(Statement::from_string(
            DbBackend::Sqlite,
            "PRAGMA foreign_keys".to_owned(),
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get_by_index::<i64>(0)
        .unwrap();
    let busy_timeout = database
        .query_one_raw(Statement::from_string(
            DbBackend::Sqlite,
            "PRAGMA busy_timeout".to_owned(),
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get_by_index::<i64>(0)
        .unwrap();

    assert_eq!(foreign_keys, 1);
    assert_eq!(busy_timeout, 5000);
}

#[tokio::test]
async fn open_database_rejects_orphaned_foreign_key_rows_in_all_tables() {
    for action in [
        "orphan-watchlist-item",
        "orphan-lineup-watchlist",
        "orphan-lineup-parent",
    ] {
        let fixture = Fixture::v1().await;
        change_v1(&fixture, action);
        let error = janus_v2::open_database(&fixture.0)
            .await
            .expect_err(&format!("{action} must fail startup validation"));
        assert!(
            error.to_string().contains("Incompatible v1 stored values"),
            "{action} returned unexpected error: {error}"
        );
    }
}

#[tokio::test]
async fn open_database_rejects_invalid_is_watched_values() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "invalid-is-watched");
    let error = janus_v2::open_database(&fixture.0)
        .await
        .expect_err("invalid is_watched value must fail startup validation");
    assert!(
        error.to_string().contains("Incompatible v1 stored values"),
        "unexpected error: {error}"
    );
}

#[tokio::test]
async fn open_database_accepts_database_after_v1_cascading_deletes() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "v1-cascading-deletes");
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = janus_v2::Watchlists(database);
    let page = lists
        .summaries(janus_v2::DiscoveryOperation::List, Default::default())
        .await
        .unwrap();
    assert_eq!(page.watchlists.len(), 1);
    assert_eq!(page.watchlists[0].watchlist.id, 42);
}
