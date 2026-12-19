use axum::{body::Body, http::Request};
use http_body_util::BodyExt;
use janus_v2::{
    CardAction, LifecycleOutcome, RotateCard, RotateOutcome, RotatedCard, SetWatched,
    SetWatchedOutcome, SkipOutcome, UndoOutcome, Watchlists,
};
use sea_orm::{ConnectionTrait, DbBackend, Statement, Value};
use serde_json::{Value as Json, json};
use std::{
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};
use tower::ServiceExt;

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
    let name = lists.record(41).await.unwrap().unwrap().name;
    let outcome = lists
        .rotate_card(rotate(101, CardAction::Watched))
        .await
        .unwrap();
    let RotateOutcome::Applied(RotatedCard {
        receipt,
        item,
        watchlist_name,
    }) = outcome
    else {
        panic!("expected applied rotation, got {outcome:?}");
    };
    assert_eq!(
        (item.id, item.is_watched, watchlist_name),
        (101, false, name)
    );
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
        lists.undo_card(receipt.clone()).await.unwrap(),
        UndoOutcome::Restored
    );
    assert!(!lists.item(41, 101).await.unwrap().unwrap().is_watched);
    assert_eq!(position(&lists, 41).await, original);
    assert_eq!(
        lists.undo_card(receipt.clone()).await.unwrap(),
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
    let RotateOutcome::Applied(RotatedCard { receipt, .. }) = outcome else {
        panic!("expected applied skip, got {outcome:?}");
    };
    assert!(!lists.item(41, 101).await.unwrap().unwrap().is_watched);
    assert_eq!(
        lists.undo_card(receipt.clone()).await.unwrap(),
        UndoOutcome::Restored
    );

    let second = lists
        .rotate_card(rotate(101, CardAction::Skip))
        .await
        .unwrap();
    let RotateOutcome::Applied(RotatedCard {
        receipt: second, ..
    }) = second
    else {
        panic!("expected second skip, got {second:?}");
    };
    let watched = lists
        .rotate_card(rotate(101, CardAction::Watched))
        .await
        .unwrap();
    assert!(matches!(watched, RotateOutcome::Applied(_)));
    assert_eq!(
        lists.undo_card(second.clone()).await.unwrap(),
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

fn post(uri: &str, content_type: &str, htmx: bool, body: String) -> Request<Body> {
    let mut request = Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", content_type);
    if htmx {
        request = request.header("hx-request", "true");
    }
    request.body(Body::from(body)).unwrap()
}

async fn text(response: axum::response::Response) -> String {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[tokio::test]
async fn json_pause_skip_and_resume_report_durable_outcomes() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    stamp(&lists, 41, "2000-01-01 00:00:00", None).await;
    let app = janus_v2::database_router(lists.0.clone());

    let paused = app
        .clone()
        .oneshot(post(
            "/watchlists/41/pause",
            "application/json",
            false,
            "{}".into(),
        ))
        .await
        .unwrap();
    assert_eq!(paused.status(), axum::http::StatusCode::OK);
    let paused_body: Json = serde_json::from_str(&text(paused).await).unwrap();
    assert_eq!(paused_body["code"], "paused");
    assert!(paused_at(&lists, 41).await.is_some());
    assert_eq!(
        position(&lists, 41).await.as_deref(),
        Some("2000-01-01 00:00:00")
    );

    let skipped = app
        .clone()
        .oneshot(post(
            "/watchlists/41/skip",
            "application/json",
            false,
            "{}".into(),
        ))
        .await
        .unwrap();
    assert_eq!(skipped.status(), axum::http::StatusCode::CONFLICT);
    let skipped_body: Json = serde_json::from_str(&text(skipped).await).unwrap();
    assert_eq!(skipped_body["code"], "validation_error");
    assert_eq!(
        skipped_body["message"],
        "Paused watchlists cannot be skipped."
    );
    assert_eq!(
        position(&lists, 41).await.as_deref(),
        Some("2000-01-01 00:00:00")
    );

    let missing = app
        .clone()
        .oneshot(post(
            "/watchlists/999999/resume",
            "application/json",
            false,
            "{}".into(),
        ))
        .await
        .unwrap();
    assert_eq!(missing.status(), axum::http::StatusCode::NOT_FOUND);

    let resumed = app
        .oneshot(post(
            "/watchlists/41/resume",
            "application/json",
            false,
            "{}".into(),
        ))
        .await
        .unwrap();
    assert_eq!(resumed.status(), axum::http::StatusCode::OK);
    assert_eq!(paused_at(&lists, 41).await, None);
    assert_eq!(
        position(&lists, 41).await.as_deref(),
        Some("2000-01-01 00:00:00")
    );
}

#[tokio::test]
async fn htmx_pause_refreshes_browse_and_drops_the_list_from_watch_now() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    let app = janus_v2::database_router(lists.0.clone());
    let response = app
        .clone()
        .oneshot(post(
            "/watchlists/41/pause",
            "application/x-www-form-urlencoded",
            true,
            "surface=browse".into(),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    assert_eq!(response.headers()["vary"], "HX-Request, Accept");
    let html = text(response).await;
    assert!(html.contains("Paused"), "{html}");
    assert!(html.contains("Watchlist paused"), "{html}");
    assert!(html.contains("hx-swap-oob=\"outerHTML\""), "{html}");

    let watch_now = app
        .clone()
        .oneshot(post(
            "/watchlists/41/pause",
            "application/x-www-form-urlencoded",
            true,
            "surface=watch-now".into(),
        ))
        .await
        .unwrap();
    assert_eq!(watch_now.status(), axum::http::StatusCode::OK);
    let watch_now_html = text(watch_now).await;
    assert!(
        watch_now_html.contains("No lineups have eligible watchlists"),
        "{watch_now_html}"
    );

    let rejected = app
        .oneshot(post(
            "/watchlists/41/skip",
            "application/x-www-form-urlencoded",
            true,
            "surface=watch-now".into(),
        ))
        .await
        .unwrap();
    assert_eq!(rejected.status(), axum::http::StatusCode::CONFLICT);
    assert_eq!(
        rejected.headers()["x-janus-message"],
        "Paused watchlists cannot be skipped."
    );
}

#[tokio::test]
async fn json_card_rotation_returns_a_receipt_and_undo_restores_it() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    let app = janus_v2::database_router(lists.0.clone());
    let rotated = app
        .clone()
        .oneshot(post(
            "/watchlists/41/rotate",
            "application/json",
            false,
            json!({"itemId": 101, "action": "watched"}).to_string(),
        ))
        .await
        .unwrap();
    assert_eq!(rotated.status(), axum::http::StatusCode::OK);
    let body: Json = serde_json::from_str(&text(rotated).await).unwrap();
    assert_eq!(body["receipt"]["action"], "watched");
    assert_eq!(body["receipt"]["itemId"], 101);
    assert!(lists.item(41, 101).await.unwrap().unwrap().is_watched);
    let applied = body["receipt"]["appliedPosition"]
        .as_str()
        .unwrap()
        .to_owned();
    let previous = body["receipt"]["previousPosition"].clone();

    let undone = app
        .oneshot(post(
            "/watchlists/41/undo",
            "application/json",
            false,
            json!({
                "itemId": 101,
                "action": "watched",
                "previousPosition": previous,
                "appliedPosition": applied,
            })
            .to_string(),
        ))
        .await
        .unwrap();
    assert_eq!(undone.status(), axum::http::StatusCode::OK);
    assert!(!lists.item(41, 101).await.unwrap().unwrap().is_watched);
}

#[tokio::test]
async fn htmx_card_skip_offers_undo_and_leaves_the_item_unwatched() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    let app = janus_v2::database_router(lists.0.clone());
    let response = app
        .oneshot(post(
            "/watchlists/41/rotate",
            "application/x-www-form-urlencoded",
            true,
            "surface=watch-now&itemId=101&action=skip".into(),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let html = text(response).await;
    assert!(html.contains("id=\"watch-now\""), "{html}");
    assert!(html.contains("moved to back of rotation"), "{html}");
    assert!(html.contains(">Undo<"), "{html}");
    assert!(!lists.item(41, 101).await.unwrap().unwrap().is_watched);
}

#[tokio::test]
async fn htmx_browse_undo_keeps_the_active_search_and_cursor() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    stamp(&lists, 41, "2000-01-01 00:00:00", None).await;
    let app = janus_v2::database_router(lists.0.clone());
    let rotated = app
        .clone()
        .oneshot(post(
            "/watchlists/41/rotate",
            "application/x-www-form-urlencoded",
            true,
            "surface=browse&query=collection&cursor=&itemId=101&action=skip".into(),
        ))
        .await
        .unwrap();
    assert_eq!(rotated.status(), axum::http::StatusCode::OK);
    let rotated = text(rotated).await;
    assert!(
        rotated.contains("name=\"query\" value=\"collection\""),
        "{rotated}"
    );
    assert!(rotated.contains("name=\"cursor\" value=\"\""), "{rotated}");
    assert!(rotated.contains(">Undo<"), "{rotated}");
    assert!(
        rotated.contains("name=\"previousPosition\" value=\"2000-01-01 00:00:00\""),
        "{rotated}"
    );
    let applied = position(&lists, 41).await.unwrap();
    assert!(
        rotated.contains(&format!("name=\"appliedPosition\" value=\"{applied}\"")),
        "{rotated}"
    );

    let undone = app
        .oneshot(post(
            "/watchlists/41/undo",
            "application/x-www-form-urlencoded",
            true,
            format!(
                "surface=browse&query=collection&cursor=&itemId=101&action=skip&previousPosition=2000-01-01%2000:00:00&appliedPosition={applied}"
            ),
        ))
        .await
        .unwrap();
    assert_eq!(undone.status(), axum::http::StatusCode::OK);
    let undone = text(undone).await;
    assert!(undone.contains("id=\"watchlist-browse\""), "{undone}");
    assert!(undone.contains("value=\"collection\""), "{undone}");
    assert!(
        undone.contains("Café 東京 &#60;collection&#62;")
            || undone.contains("Café 東京 &lt;collection&gt;")
            || undone.contains("Café 東京 <collection>"),
        "{undone}"
    );
    assert!(
        !undone.contains(">ΟΣ<") && !undone.contains("ΟΣ"),
        "{undone}"
    );
}

#[tokio::test]
async fn watch_now_lists_eligible_cards_and_browse_keeps_pause() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    let app = janus_v2::database_router(lists.0.clone());
    let watch_now = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(watch_now.status(), axum::http::StatusCode::OK);
    let watch_now = text(watch_now).await;
    assert!(
        watch_now.contains("<h1 class=\"home-title\">Watch Now</h1>"),
        "{watch_now}"
    );
    assert!(
        watch_now.contains("/watchlists/41/menu?surface=watch-now"),
        "{watch_now}"
    );
    assert!(watch_now.contains("Mark "), "{watch_now}");
    assert!(watch_now.contains("aria-current=\"page\""), "{watch_now}");
    assert!(!watch_now.contains("Application is running"), "{watch_now}");
    assert!(
        !watch_now.contains(">ΟΣ<") && !watch_now.contains("ΟΣ"),
        "{watch_now}"
    );

    let watch_now_menu = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(
                    "/watchlists/41/menu?surface=watch-now&menuId=card-menu-41-watch-now-system-tv",
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(watch_now_menu.status(), axum::http::StatusCode::OK);
    let watch_now_menu = text(watch_now_menu).await;
    assert!(
        watch_now_menu.contains("Move to back of rotation"),
        "{watch_now_menu}"
    );

    let browse = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let browse = text(browse).await;
    assert!(browse.contains("Watchlist actions for"), "{browse}");
    assert!(
        browse.contains("/watchlists/41/menu?surface=browse"),
        "{browse}"
    );
    assert!(
        browse.contains("hx-post=\"/watchlists/41/rotate\""),
        "{browse}"
    );

    let browse_menu = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/menu?surface=browse&menuId=card-menu-41-browse")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(browse_menu.status(), axum::http::StatusCode::OK);
    let browse_menu = text(browse_menu).await;
    assert!(browse_menu.contains("Pause watchlist"), "{browse_menu}");
    assert!(browse_menu.contains("Delete watchlist"), "{browse_menu}");

    let invalid_surface = app
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/menu?surface=unknown")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        invalid_surface.status(),
        axum::http::StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn htmx_browse_rotate_uses_oob_swaps_and_undo_preserves_loaded_watermark() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    for index in 0..55 {
        execute(
            &lists,
            "INSERT INTO watchlists(id, name, item_order_mode, last_watched_at) VALUES(?, ?, 'release', ?)",
            vec![
                (200 + index).into(),
                format!("Rotation {index:02}").into(),
                format!("2024-01-01 00:{:02}:00.000", index).into(),
            ],
        )
        .await;
        execute(
            &lists,
            "INSERT INTO watchlist_items(id, watchlist_id, tmdb_id, source, media_type, title, is_watched) VALUES(?, ?, ?, 'tmdb', 'movie', ?, 0)",
            vec![
                (2000 + index).into(),
                (200 + index).into(),
                format!("rot-{index}").into(),
                format!("Movie {index}").into(),
            ],
        )
        .await;
    }
    let app = janus_v2::database_router(lists.0.clone());

    // Skip on card #200 while 55 cards are loaded (56 total active including #41):
    // #200 rotates past the 55-card watermark, so server deletes only #watchlist-card-200-browse via OOB.
    let skipped = app
        .clone()
        .oneshot(post(
            "/watchlists/200/rotate",
            "application/x-www-form-urlencoded",
            true,
            "surface=browse&query=&cursor=&loaded=55&itemId=2000&action=skip".into(),
        ))
        .await
        .unwrap();
    assert_eq!(skipped.status(), axum::http::StatusCode::OK);
    assert_eq!(skipped.headers()["hx-reswap"], "none");
    let skipped_html = text(skipped).await;
    assert!(
        !skipped_html.contains("id=\"watchlist-browse\""),
        "{skipped_html}"
    );
    assert!(
        skipped_html.contains("id=\"watchlist-card-200-browse\" hx-swap-oob=\"delete\""),
        "{skipped_html}"
    );
    assert!(skipped_html.contains(">Undo<"), "{skipped_html}");

    // Watching the sole item of #201 completes it -> deletes card via OOB and updates #watchlist-lifecycle-sections OOB.
    let completed = app
        .clone()
        .oneshot(post(
            "/watchlists/201/rotate",
            "application/x-www-form-urlencoded",
            true,
            "surface=browse&query=&cursor=&loaded=55&itemId=2001&action=watched".into(),
        ))
        .await
        .unwrap();
    assert_eq!(completed.status(), axum::http::StatusCode::OK);
    assert_eq!(completed.headers()["hx-reswap"], "none");
    let completed_html = text(completed).await;
    assert!(
        completed_html.contains("id=\"watchlist-card-201-browse\" hx-swap-oob=\"delete\""),
        "{completed_html}"
    );
    assert!(
        completed_html.contains("id=\"watchlist-lifecycle-sections\"")
            && completed_html.contains("Completed (1)"),
        "{completed_html}"
    );

    // Undo honors loaded=55 so it restores all loaded cards instead of resetting to 50.
    let applied = position(&lists, 200).await.unwrap();
    let undone = app
        .oneshot(post(
            "/watchlists/200/undo",
            "application/x-www-form-urlencoded",
            true,
            format!(
                "surface=browse&query=&cursor=&loaded=55&itemId=2000&action=skip&previousPosition=2024-01-01%2000:00:00.000&appliedPosition={applied}"
            ),
        ))
        .await
        .unwrap();
    assert_eq!(undone.status(), axum::http::StatusCode::OK);
    let undone_html = text(undone).await;
    assert_eq!(
        undone_html.matches("data-watchlist-id=\"").count(),
        55,
        "{undone_html}"
    );
    assert!(undone_html.contains("Rotation 00"), "{undone_html}");
}
