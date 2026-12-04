mod common;

use common::{Fixture, schema_snapshot};
use janus_v2::{
    DeleteOutcome, LineupReference, Watchlists, create_custom_lineup, set_lineup_watchlists,
};
use sea_orm::{ConnectionTrait, DbBackend, Statement, Value};

async fn open(fixture: &Fixture) -> Watchlists {
    Watchlists(janus_v2::open_database(&fixture.0).await.unwrap())
}

async fn count(lists: &Watchlists, sql: &str, id: i64) -> i64 {
    lists
        .0
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            sql,
            vec![Value::from(id)],
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get_by_index(0)
        .unwrap()
}

#[tokio::test]
async fn delete_watchlist_removes_the_row_and_reports_a_second_delete_as_missing() {
    let fixture = Fixture::v1().await;
    let lists = open(&fixture).await;
    assert_eq!(
        lists.delete_watchlist(41).await.unwrap(),
        DeleteOutcome::Deleted
    );
    assert!(lists.record(41).await.unwrap().is_none());
    assert_eq!(
        lists.delete_watchlist(41).await.unwrap(),
        DeleteOutcome::NotFound
    );
    assert_eq!(
        lists.delete_watchlist(999_999).await.unwrap(),
        DeleteOutcome::NotFound
    );
}

#[tokio::test]
async fn delete_watchlist_cascades_items_and_lineup_memberships_and_leaves_other_lists() {
    let fixture = Fixture::v1().await;
    let lists = open(&fixture).await;
    let before_schema = schema_snapshot(&lists.0).await;
    lists
        .0
        .execute_raw(Statement::from_string(
            DbBackend::Sqlite,
            "INSERT INTO watchlist_items(watchlist_id, tmdb_id, source, media_type, title) VALUES(42, 'keep', 'tmdb', 'movie', 'Keep')".to_owned(),
        ))
        .await
        .unwrap();
    let kept_items = count(
        &lists,
        "SELECT COUNT(*) FROM watchlist_items WHERE watchlist_id=?",
        42,
    )
    .await;
    assert_eq!(kept_items, 1);
    let doomed_items = count(
        &lists,
        "SELECT COUNT(*) FROM watchlist_items WHERE watchlist_id=?",
        41,
    )
    .await;
    assert!(doomed_items > 0);
    let lineup_id = create_custom_lineup(&lists, "Delete cascade")
        .await
        .unwrap();
    set_lineup_watchlists(&lists, LineupReference::Custom(lineup_id), &[41, 42])
        .await
        .unwrap();
    assert_eq!(
        count(
            &lists,
            "SELECT COUNT(*) FROM lineup_watchlists WHERE watchlist_id=?",
            41,
        )
        .await,
        1
    );

    assert_eq!(
        lists.delete_watchlist(41).await.unwrap(),
        DeleteOutcome::Deleted
    );

    assert_eq!(
        count(&lists, "SELECT COUNT(*) FROM watchlists WHERE id=?", 41).await,
        0
    );
    assert_eq!(
        count(
            &lists,
            "SELECT COUNT(*) FROM watchlist_items WHERE watchlist_id=?",
            41,
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &lists,
            "SELECT COUNT(*) FROM lineup_watchlists WHERE watchlist_id=?",
            41,
        )
        .await,
        0
    );
    assert_eq!(
        count(&lists, "SELECT COUNT(*) FROM watchlists WHERE id=?", 42).await,
        1
    );
    assert_eq!(
        count(
            &lists,
            "SELECT COUNT(*) FROM watchlist_items WHERE watchlist_id=?",
            42,
        )
        .await,
        kept_items
    );
    assert_eq!(
        count(
            &lists,
            "SELECT COUNT(*) FROM lineup_watchlists WHERE watchlist_id=?",
            42,
        )
        .await,
        1
    );
    assert_eq!(
        count(&lists, "SELECT COUNT(*) FROM lineups WHERE id=?", lineup_id).await,
        1
    );
    assert_eq!(schema_snapshot(&lists.0).await, before_schema);
    assert!(fixture.0.is_file());
}

#[tokio::test]
async fn opening_a_missing_database_does_not_create_one() {
    let missing = std::env::temp_dir().join(format!(
        "janus-v2-delete-missing-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    assert!(!missing.exists());
    assert!(janus_v2::open_database(&missing).await.is_err());
    assert!(!missing.exists());
}
