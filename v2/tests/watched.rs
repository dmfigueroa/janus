use janus_v2::{SetWatched, SetWatchedOutcome, Watchlists};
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
            "janus-v2-watched-{}-{}.db",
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

const ORIGINAL_RECENCY: &str = "2024-01-10 00:00:00";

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

async fn seed_item(lists: &Watchlists, item_id: i64, watched: bool) {
    execute(
        lists,
        "UPDATE watchlist_items SET is_watched=? WHERE id=?",
        vec![i64::from(watched).into(), item_id.into()],
    )
    .await;
    execute(
        lists,
        "UPDATE watchlists SET last_watched_at=? WHERE id=41",
        vec![ORIGINAL_RECENCY.into()],
    )
    .await;
}

fn command(
    item_id: i64,
    is_watched: bool,
    update_watchlist_recency: bool,
    expect_watchlist_id: Option<i64>,
) -> SetWatched {
    SetWatched {
        item_id,
        is_watched,
        update_watchlist_recency,
        expect_watchlist_id,
    }
}

async fn is_watched(lists: &Watchlists, item_id: i64) -> bool {
    lists.item(41, item_id).await.unwrap().unwrap().is_watched
}

async fn last_watched_at(lists: &Watchlists) -> Option<String> {
    lists.record(41).await.unwrap().unwrap().last_watched_at
}

#[tokio::test]
async fn set_watched_persists_the_target_and_recomputes_progress() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    let before = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(before.watchlist.stats.watched_items, 1);
    assert_eq!(before.watchlist.stats.total_items, 3);

    let first = lists
        .set_watched(command(101, true, true, Some(41)))
        .await
        .unwrap();
    assert_eq!(first, SetWatchedOutcome::Updated { watchlist_id: 41 });
    let second = lists
        .set_watched(command(103, true, true, Some(41)))
        .await
        .unwrap();
    assert_eq!(second, SetWatchedOutcome::Updated { watchlist_id: 41 });

    let detail = lists.detail(41).await.unwrap().unwrap();
    assert!(detail.items.iter().all(|item| item.is_watched));
    assert_eq!(detail.watchlist.stats.total_items, 3);
    assert_eq!(detail.watchlist.stats.watched_items, 3);
    assert_eq!(detail.watchlist.stats.progress, 100);
    assert!(detail.watchlist.stats.next_unwatched.is_none());
}

#[tokio::test]
async fn set_watched_changes_recency_only_on_a_rising_edge_when_requested() {
    let cases = [
        (false, true, true, true),
        (true, true, true, false),
        (true, false, true, false),
        (false, false, true, false),
        (false, true, false, false),
    ];
    for (stored, target, recency, changes_recency) in cases {
        let fixture = Fixture::v1();
        let lists = lists(&fixture).await;
        seed_item(&lists, 101, stored).await;

        let outcome = lists
            .set_watched(command(101, target, recency, None))
            .await
            .unwrap();
        let changed = stored != target;
        assert_eq!(
            outcome,
            if changed {
                SetWatchedOutcome::Updated { watchlist_id: 41 }
            } else {
                SetWatchedOutcome::Unchanged { watchlist_id: 41 }
            },
            "stored {stored} target {target} recency {recency}"
        );
        assert_eq!(
            is_watched(&lists, 101).await,
            target,
            "stored {stored} target {target} recency {recency}"
        );
        let persisted = last_watched_at(&lists).await;
        if changes_recency {
            assert_ne!(
                persisted.as_deref(),
                Some(ORIGINAL_RECENCY),
                "stored {stored} target {target} recency {recency}"
            );
        } else {
            assert_eq!(
                persisted.as_deref(),
                Some(ORIGINAL_RECENCY),
                "stored {stored} target {target} recency {recency}"
            );
        }
    }
}

#[tokio::test]
async fn set_watched_returns_not_found_for_a_missing_item() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    let before = last_watched_at(&lists).await;
    let outcome = lists
        .set_watched(command(999_999, true, true, None))
        .await
        .unwrap();
    assert_eq!(outcome, SetWatchedOutcome::NotFound);
    assert!(!is_watched(&lists, 101).await);
    assert_eq!(last_watched_at(&lists).await, before);
}

#[tokio::test]
async fn set_watched_returns_not_found_when_the_item_belongs_to_another_watchlist() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_item(&lists, 101, false).await;
    let outcome = lists
        .set_watched(command(101, true, true, Some(42)))
        .await
        .unwrap();
    assert_eq!(outcome, SetWatchedOutcome::NotFound);
    assert!(!is_watched(&lists, 101).await);
    assert_eq!(
        last_watched_at(&lists).await.as_deref(),
        Some(ORIGINAL_RECENCY)
    );
}

#[tokio::test]
async fn set_watched_rolls_back_the_item_when_the_recency_write_aborts() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_item(&lists, 101, false).await;
    execute(
        &lists,
        "CREATE TRIGGER reject_watched_recency BEFORE UPDATE OF last_watched_at ON watchlists \
         BEGIN SELECT RAISE(ABORT, 'recency rejected'); END",
        Vec::new(),
    )
    .await;

    let error = lists
        .set_watched(command(101, true, true, None))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("recency rejected"), "{error}");
    assert!(!is_watched(&lists, 101).await);
    assert_eq!(
        last_watched_at(&lists).await.as_deref(),
        Some(ORIGINAL_RECENCY)
    );
}

#[tokio::test]
async fn set_watched_keeps_last_watched_at_strictly_increasing_across_rising_edges() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_item(&lists, 101, false).await;
    seed_item(&lists, 103, false).await;

    assert_eq!(
        lists
            .set_watched(command(101, true, true, None))
            .await
            .unwrap(),
        SetWatchedOutcome::Updated { watchlist_id: 41 }
    );
    let first = last_watched_at(&lists).await.expect("first rising edge");
    assert_ne!(first, ORIGINAL_RECENCY);

    assert_eq!(
        lists
            .set_watched(command(103, true, true, None))
            .await
            .unwrap(),
        SetWatchedOutcome::Updated { watchlist_id: 41 }
    );
    let second = last_watched_at(&lists).await.expect("second rising edge");
    assert!(second > first, "first {first} second {second}");

    assert_eq!(
        lists
            .set_watched(command(101, true, true, None))
            .await
            .unwrap(),
        SetWatchedOutcome::Unchanged { watchlist_id: 41 }
    );
    assert_eq!(
        last_watched_at(&lists).await.as_deref(),
        Some(second.as_str())
    );
    assert!(is_watched(&lists, 101).await);
    assert!(is_watched(&lists, 103).await);
}
