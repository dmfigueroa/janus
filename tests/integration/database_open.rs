use crate::common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{SqliteLock, TempDb, set_rollback_journal};
use tower::ServiceExt;

#[tokio::test]
async fn missing_database_is_created_and_baselined() {
    let fixture = TempDb::empty();
    assert!(!fixture.0.exists());
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    assert!(fixture.0.is_file());
    database.close().await.unwrap();
}

#[tokio::test]
async fn incompatible_database_is_rejected_without_modification() {
    let fixture = TempDb::empty();
    std::fs::write(&fixture.0, b"not a SQLite database").unwrap();
    assert!(janus_v2::open_database(&fixture.0).await.is_err());
    assert_eq!(std::fs::read(&fixture.0).unwrap(), b"not a SQLite database");
}

#[tokio::test]
async fn existing_wal_database_remains_readable() {
    let wal = TempDb::seeded().await;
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
    let fixture = TempDb::empty();
    let parent = fixture.0.parent().unwrap().join("janus-missing-parent");
    let path = parent.join("nested.sqlite");
    assert!(!parent.exists());
    let database = janus_v2::open_database(&path).await.unwrap();
    assert!(path.is_file());
    database.close().await.unwrap();
    let _ = std::fs::remove_dir_all(parent);
}

#[tokio::test]
async fn exclusive_lock_fails_within_the_configured_startup_bound() {
    let fixture = TempDb::seeded().await;
    set_rollback_journal(&fixture.0).await;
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
    let fixture = TempDb::seeded().await;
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
