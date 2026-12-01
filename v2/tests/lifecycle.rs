use janus_v2::{
    CardAction, LifecycleOutcome, RotateCard, RotateOutcome, SetWatched, SetWatchedOutcome,
    SkipOutcome, UndoCard, UndoOutcome, Watchlists,
};
use sea_orm::{ConnectionTrait, DbBackend, Statement, Value};
use std::{
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn v1() -> Self {
        let path = std::env::temp_dir().join(format!(
            "janus-v2-lifecycle-{}-{}.db",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let status = Command::new(std::env::var("JANUS_TEST_NODE").unwrap_or("node".into()))
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/create_v1_fixture.cjs"
            ))
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success(), "v1 fixture creation failed");
        Self(path)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let mut wal = self.0.as_os_str().to_os_string();
        wal.push("-wal");
        let _ = std::fs::remove_file(wal);
        let mut shm = self.0.as_os_str().to_os_string();
        shm.push("-shm");
        let _ = std::fs::remove_file(shm);
    }
}

async fn lists(fixture: &Fixture) -> Watchlists {
    Watchlists(janus_v2::open_database(&fixture.0).await.unwrap())
}

async fn execute(lists: &Watchlists, sql: &str, values: Vec<Value>) {
    lists
        .0
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            sql,
            values,
        ))
        .await
        .unwrap();
}

async fn stamp(lists: &Watchlists, id: i64, last_watched_at: &str, paused_at: Option<&str>) {
    execute(
        lists,
        "UPDATE watchlists SET last_watched_at=?, paused_at=? WHERE id=?",
        vec![
            last_watched_at.into(),
            paused_at.map(str::to_owned).into(),
            id.into(),
        ],
    )
    .await;
}

async fn position(lists: &Watchlists, id: i64) -> Option<String> {
    lists.record(id).await.unwrap().unwrap().last_watched_at
}

async fn paused_at(lists: &Watchlists, id: i64) -> Option<String> {
    lists.record(id).await.unwrap().unwrap().paused_at
}

fn watched(item_id: i64, is_watched: bool, recency: bool) -> SetWatched {
    SetWatched {
        item_id,
        is_watched,
        update_watchlist_recency: recency,
        expect_watchlist_id: Some(41),
    }
}

fn rotate(item_id: i64, action: CardAction) -> RotateCard {
    RotateCard {
        watchlist_id: 41,
        item_id,
        action,
    }
}

fn undo(receipt: &janus_v2::CardReceipt) -> UndoCard {
    UndoCard {
        watchlist_id: receipt.watchlist_id,
        item_id: receipt.item_id,
        action: receipt.action,
        previous_position: receipt.previous_position.clone(),
        applied_position: receipt.applied_position.clone(),
    }
}

#[tokio::test]
async fn pause_resume_and_skip_reject_missing_watchlists() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    assert_eq!(
        lists.pause_watchlist(999_999).await.unwrap(),
        LifecycleOutcome::NotFound
    );
    assert_eq!(
        lists.resume_watchlist(999_999).await.unwrap(),
        LifecycleOutcome::NotFound
    );
    assert_eq!(
        lists.skip_watchlist(999_999).await.unwrap(),
        SkipOutcome::NotFound
    );
}

#[tokio::test]
async fn pause_stamps_once_and_resume_clears_without_moving_rotation() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    stamp(&lists, 41, "2000-01-01 00:00:00", None).await;

    assert_eq!(
        lists.pause_watchlist(41).await.unwrap(),
        LifecycleOutcome::Updated
    );
    let stamped = paused_at(&lists, 41).await.expect("pause stamp");
    assert_eq!(
        position(&lists, 41).await.as_deref(),
        Some("2000-01-01 00:00:00")
    );

    assert_eq!(
        lists.pause_watchlist(41).await.unwrap(),
        LifecycleOutcome::Updated
    );
    assert_eq!(
        paused_at(&lists, 41).await.as_deref(),
        Some(stamped.as_str())
    );
    assert_eq!(
        position(&lists, 41).await.as_deref(),
        Some("2000-01-01 00:00:00")
    );

    assert_eq!(
        lists.resume_watchlist(41).await.unwrap(),
        LifecycleOutcome::Updated
    );
    assert_eq!(paused_at(&lists, 41).await, None);
    assert_eq!(
        position(&lists, 41).await.as_deref(),
        Some("2000-01-01 00:00:00")
    );
    assert_eq!(
        lists.resume_watchlist(41).await.unwrap(),
        LifecycleOutcome::Updated
    );
    assert_eq!(paused_at(&lists, 41).await, None);
    assert_eq!(
        position(&lists, 41).await.as_deref(),
        Some("2000-01-01 00:00:00")
    );
}

#[tokio::test]
async fn skip_rejects_paused_lists_and_moves_unpaused_lists_to_the_back() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    stamp(
        &lists,
        41,
        "2000-01-01 00:00:00",
        Some("2024-06-01 00:00:00"),
    )
    .await;
    let before = lists.item(41, 101).await.unwrap().unwrap().is_watched;

    assert_eq!(lists.skip_watchlist(41).await.unwrap(), SkipOutcome::Paused);
    assert_eq!(
        position(&lists, 41).await.as_deref(),
        Some("2000-01-01 00:00:00")
    );
    assert_eq!(
        paused_at(&lists, 41).await.as_deref(),
        Some("2024-06-01 00:00:00")
    );
    assert_eq!(
        lists.item(41, 101).await.unwrap().unwrap().is_watched,
        before
    );

    assert_eq!(
        lists.resume_watchlist(41).await.unwrap(),
        LifecycleOutcome::Updated
    );
    assert_eq!(
        lists.skip_watchlist(41).await.unwrap(),
        SkipOutcome::Skipped
    );
    let skipped = position(&lists, 41).await.expect("skip position");
    assert_ne!(skipped, "2000-01-01 00:00:00");
    assert_eq!(
        lists.item(41, 101).await.unwrap().unwrap().is_watched,
        before
    );
    assert_eq!(paused_at(&lists, 41).await, None);
}

#[tokio::test]
async fn skip_and_watch_keep_rotation_order_strictly_increasing() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    stamp(&lists, 41, "2000-01-01 00:00:00", None).await;
    stamp(&lists, 42, "2000-01-02 00:00:00", None).await;

    assert_eq!(
        lists.skip_watchlist(41).await.unwrap(),
        SkipOutcome::Skipped
    );
    let first_back = position(&lists, 41).await.expect("first skip");
    let second_position = position(&lists, 42).await.expect("second position");
    assert!(first_back > second_position);

    assert_eq!(
        lists.skip_watchlist(42).await.unwrap(),
        SkipOutcome::Skipped
    );
    let second_back = position(&lists, 42).await.expect("second skip");
    assert!(second_back > first_back);

    let watched_outcome = lists.set_watched(watched(101, true, true)).await.unwrap();
    assert_eq!(
        watched_outcome,
        SetWatchedOutcome::Updated { watchlist_id: 41 }
    );
    let watched_back = position(&lists, 41).await.expect("watch position");
    assert!(watched_back > second_back);

    assert_eq!(
        lists.skip_watchlist(42).await.unwrap(),
        SkipOutcome::Skipped
    );
    lists.set_watched(watched(101, true, true)).await.unwrap();
    let repeated = position(&lists, 41).await.expect("repeated watch");
    let after_second_skip = position(&lists, 42).await.expect("later skip");
    assert!(after_second_skip > watched_back);
    assert_eq!(repeated, watched_back);
}

#[tokio::test]
async fn eligibility_follows_pause_completion_and_emptying_without_moving_pause() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    let original = position(&lists, 41).await;
    let summary = |lists: &Watchlists| {
        let lists = lists.clone();
        async move {
            lists
                .all_summaries()
                .await
                .unwrap()
                .into_iter()
                .find(|summary| summary.watchlist.id == 41)
                .unwrap()
        }
    };

    let open = summary(&lists).await;
    assert!(open.eligible());
    assert_eq!(
        lists.pause_watchlist(41).await.unwrap(),
        LifecycleOutcome::Updated
    );
    let paused = summary(&lists).await;
    let stamp = paused.watchlist.paused_at.clone();
    assert!(stamp.is_some());
    assert!(!paused.eligible());

    for item_id in [101_i64, 103] {
        assert_eq!(
            lists
                .set_watched(watched(item_id, true, false))
                .await
                .unwrap(),
            SetWatchedOutcome::Updated { watchlist_id: 41 }
        );
    }
    let completed = summary(&lists).await;
    assert!(completed.is_completed());
    assert!(!completed.eligible());
    assert_eq!(completed.watchlist.paused_at, stamp);
    assert_eq!(completed.watchlist.last_watched_at, original);

    assert_eq!(
        lists.set_watched(watched(101, false, false)).await.unwrap(),
        SetWatchedOutcome::Updated { watchlist_id: 41 }
    );
    let reopened = summary(&lists).await;
    assert!(!reopened.eligible());
    assert!(reopened.is_paused());
    assert_eq!(reopened.watchlist.paused_at, stamp);
    assert_eq!(reopened.watchlist.last_watched_at, original);

    execute(
        &lists,
        "DELETE FROM watchlist_items WHERE watchlist_id=?",
        vec![41.into()],
    )
    .await;
    let emptied = summary(&lists).await;
    assert!(emptied.is_empty());
    assert!(!emptied.eligible());
    assert_eq!(emptied.watchlist.paused_at, stamp);
    assert_eq!(emptied.watchlist.last_watched_at, original);

    assert_eq!(
        lists.resume_watchlist(41).await.unwrap(),
        LifecycleOutcome::Updated
    );
    let resumed = summary(&lists).await;
    assert!(resumed.is_empty());
    assert!(!resumed.eligible());
    assert_eq!(resumed.watchlist.paused_at, None);
    assert_eq!(resumed.watchlist.last_watched_at, original);
}

#[tokio::test]
async fn card_watch_restores_the_item_and_rotation_on_undo() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    let original = position(&lists, 41).await;
    let outcome = lists
        .rotate_card(rotate(101, CardAction::Watched))
        .await
        .unwrap();
    let RotateOutcome::Applied(receipt) = outcome else {
        panic!("expected applied rotation, got {outcome:?}");
    };
    assert_eq!(receipt.previous_position, original);
    assert_ne!(
        receipt.applied_position,
        original.clone().unwrap_or_default()
    );
    assert!(lists.item(41, 101).await.unwrap().unwrap().is_watched);
    assert_eq!(
        position(&lists, 41).await.as_deref(),
        Some(receipt.applied_position.as_str())
    );

    assert_eq!(
        lists.undo_card(undo(&receipt)).await.unwrap(),
        UndoOutcome::Restored
    );
    assert!(!lists.item(41, 101).await.unwrap().unwrap().is_watched);
    assert_eq!(position(&lists, 41).await, original);
    assert_eq!(
        lists.undo_card(undo(&receipt)).await.unwrap(),
        UndoOutcome::Unavailable
    );
}

#[tokio::test]
async fn card_skip_leaves_items_unwatched_and_rejects_stale_or_newer_undo() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    assert!(matches!(
        lists
            .rotate_card(rotate(999_999, CardAction::Watched))
            .await
            .unwrap(),
        RotateOutcome::Stale
    ));
    assert!(!lists.item(41, 101).await.unwrap().unwrap().is_watched);

    let outcome = lists
        .rotate_card(rotate(101, CardAction::Skip))
        .await
        .unwrap();
    let RotateOutcome::Applied(receipt) = outcome else {
        panic!("expected applied skip, got {outcome:?}");
    };
    assert!(!lists.item(41, 101).await.unwrap().unwrap().is_watched);
    assert_eq!(
        lists.undo_card(undo(&receipt)).await.unwrap(),
        UndoOutcome::Restored
    );

    let second = lists
        .rotate_card(rotate(101, CardAction::Skip))
        .await
        .unwrap();
    let RotateOutcome::Applied(second) = second else {
        panic!("expected second skip, got {second:?}");
    };
    let watched = lists
        .rotate_card(rotate(101, CardAction::Watched))
        .await
        .unwrap();
    assert!(matches!(watched, RotateOutcome::Applied(_)));
    assert_eq!(
        lists.undo_card(undo(&second)).await.unwrap(),
        UndoOutcome::Unavailable
    );
    assert!(lists.item(41, 101).await.unwrap().unwrap().is_watched);
}

#[tokio::test]
async fn card_rotation_rejects_a_paused_watchlist_without_writing() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    stamp(
        &lists,
        41,
        "2000-01-01 00:00:00",
        Some("2024-06-01 00:00:00"),
    )
    .await;
    assert_eq!(
        lists
            .rotate_card(rotate(101, CardAction::Skip))
            .await
            .unwrap(),
        RotateOutcome::Inactive
    );
    assert_eq!(
        lists
            .rotate_card(rotate(101, CardAction::Watched))
            .await
            .unwrap(),
        RotateOutcome::Inactive
    );
    assert_eq!(
        position(&lists, 41).await.as_deref(),
        Some("2000-01-01 00:00:00")
    );
    assert!(!lists.item(41, 101).await.unwrap().unwrap().is_watched);
    assert_eq!(
        paused_at(&lists, 41).await.as_deref(),
        Some("2024-06-01 00:00:00")
    );
}
