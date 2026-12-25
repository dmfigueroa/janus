use crate::common::seeded_memory_db;
use axum::{body::Body, http::Request};
use http_body_util::BodyExt;
use janus_v2::{
    CardAction, LifecycleOutcome, RotateCard, RotateOutcome, RotatedCard, SetWatched, SetWatchedOutcome, SkipOutcome,
    UndoOutcome, Watchlists,
};
use sea_orm::{ConnectionTrait, DbBackend, Statement, Value};
use serde_json::Value as Json;
use tower::ServiceExt;

async fn lists() -> Watchlists {
    Watchlists(seeded_memory_db().await)
}

async fn execute(lists: &Watchlists, sql: &str, values: Vec<Value>) {
    lists.0.execute_raw(Statement::from_sql_and_values(DbBackend::Sqlite, sql, values)).await.unwrap();
}

async fn stamp(lists: &Watchlists, id: i64, last_watched_at: &str, paused_at: Option<&str>) {
    execute(
        lists,
        "UPDATE watchlists SET last_watched_at=?, paused_at=? WHERE id=?",
        vec![last_watched_at.into(), paused_at.map(str::to_owned).into(), id.into()],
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
    SetWatched { item_id, is_watched, update_watchlist_recency: recency, expect_watchlist_id: Some(41) }
}

fn rotate(item_id: i64, action: CardAction) -> RotateCard {
    RotateCard { watchlist_id: 41, item_id, action }
}

#[tokio::test]
async fn pause_stamps_once_and_resume_clears_without_moving_rotation() {
    let lists = lists().await;
    stamp(&lists, 41, "2000-01-01 00:00:00", None).await;

    assert_eq!(lists.pause_watchlist(41).await.unwrap(), LifecycleOutcome::Updated);
    let stamped = paused_at(&lists, 41).await.expect("pause stamp");
    assert_eq!(position(&lists, 41).await.as_deref(), Some("2000-01-01 00:00:00"));

    assert_eq!(lists.pause_watchlist(41).await.unwrap(), LifecycleOutcome::Updated);
    assert_eq!(paused_at(&lists, 41).await.as_deref(), Some(stamped.as_str()));

    assert_eq!(lists.resume_watchlist(41).await.unwrap(), LifecycleOutcome::Updated);
    assert_eq!(paused_at(&lists, 41).await, None);
    assert_eq!(position(&lists, 41).await.as_deref(), Some("2000-01-01 00:00:00"));
}

#[tokio::test]
async fn skip_rejects_paused_lists_and_moves_unpaused_lists_to_the_back() {
    let lists = lists().await;
    stamp(&lists, 41, "2000-01-01 00:00:00", Some("2024-06-01 00:00:00")).await;
    let before = lists.item(41, 101).await.unwrap().unwrap().is_watched;

    assert_eq!(lists.skip_watchlist(41).await.unwrap(), SkipOutcome::Paused);
    assert_eq!(position(&lists, 41).await.as_deref(), Some("2000-01-01 00:00:00"));
    assert_eq!(paused_at(&lists, 41).await.as_deref(), Some("2024-06-01 00:00:00"));
    assert_eq!(lists.item(41, 101).await.unwrap().unwrap().is_watched, before);

    assert_eq!(lists.resume_watchlist(41).await.unwrap(), LifecycleOutcome::Updated);
    assert_eq!(lists.skip_watchlist(41).await.unwrap(), SkipOutcome::Skipped);
    assert_ne!(position(&lists, 41).await.as_deref(), Some("2000-01-01 00:00:00"));
    assert_eq!(lists.item(41, 101).await.unwrap().unwrap().is_watched, before);
}

#[tokio::test]
async fn skip_and_watch_keep_rotation_order_strictly_increasing() {
    let lists = lists().await;
    stamp(&lists, 41, "2000-01-01 00:00:00", None).await;
    stamp(&lists, 42, "2000-01-02 00:00:00", None).await;

    assert_eq!(lists.skip_watchlist(41).await.unwrap(), SkipOutcome::Skipped);
    let first_back = position(&lists, 41).await.unwrap();
    let second_position = position(&lists, 42).await.unwrap();
    assert!(first_back > second_position);

    assert_eq!(lists.skip_watchlist(42).await.unwrap(), SkipOutcome::Skipped);
    let second_back = position(&lists, 42).await.unwrap();
    assert!(second_back > first_back);

    assert_eq!(
        lists.set_watched(watched(101, true, true)).await.unwrap(),
        SetWatchedOutcome::Updated { watchlist_id: 41 }
    );
    let watched_back = position(&lists, 41).await.unwrap();
    assert!(watched_back > second_back);

    assert_eq!(lists.skip_watchlist(42).await.unwrap(), SkipOutcome::Skipped);
    lists.set_watched(watched(101, true, true)).await.unwrap();
    assert!(position(&lists, 42).await.unwrap() > watched_back);
    assert_eq!(position(&lists, 41).await.as_deref(), Some(watched_back.as_str()));
}

#[tokio::test]
async fn eligibility_follows_pause_completion_and_emptying_without_moving_pause() {
    let lists = lists().await;
    let original = position(&lists, 41).await;
    let summary = |lists: &Watchlists| {
        let lists = lists.clone();
        async move { lists.all_summaries().await.unwrap().into_iter().find(|summary| summary.watchlist.id == 41).unwrap() }
    };

    assert!(summary(&lists).await.eligible());
    assert_eq!(lists.pause_watchlist(41).await.unwrap(), LifecycleOutcome::Updated);
    let paused = summary(&lists).await;
    let stamp = paused.watchlist.paused_at.clone();
    assert!(stamp.is_some() && !paused.eligible());

    for item_id in [101_i64, 103] {
        assert_eq!(
            lists.set_watched(watched(item_id, true, false)).await.unwrap(),
            SetWatchedOutcome::Updated { watchlist_id: 41 }
        );
    }
    let completed = summary(&lists).await;
    assert!(completed.is_completed() && !completed.eligible());
    assert_eq!(completed.watchlist.paused_at, stamp);
    assert_eq!(completed.watchlist.last_watched_at, original);

    assert_eq!(
        lists.set_watched(watched(101, false, false)).await.unwrap(),
        SetWatchedOutcome::Updated { watchlist_id: 41 }
    );
    let reopened = summary(&lists).await;
    assert!(!reopened.eligible() && reopened.is_paused());

    execute(&lists, "DELETE FROM watchlist_items WHERE watchlist_id=?", vec![41.into()]).await;
    let emptied = summary(&lists).await;
    assert!(emptied.is_empty() && !emptied.eligible());
    assert_eq!(emptied.watchlist.paused_at, stamp);

    assert_eq!(lists.resume_watchlist(41).await.unwrap(), LifecycleOutcome::Updated);
    let resumed = summary(&lists).await;
    assert!(resumed.is_empty() && !resumed.eligible() && resumed.watchlist.paused_at.is_none());
}

#[tokio::test]
async fn card_watch_restores_the_item_and_rotation_on_undo() {
    let lists = lists().await;
    let original = position(&lists, 41).await;
    let name = lists.record(41).await.unwrap().unwrap().name;
    let RotateOutcome::Applied(RotatedCard { receipt, item, watchlist_name }) =
        lists.rotate_card(rotate(101, CardAction::Watched)).await.unwrap()
    else {
        panic!("expected applied rotation");
    };
    assert_eq!((item.id, item.is_watched, watchlist_name), (101, false, name));
    assert_eq!(receipt.previous_position, original);
    assert!(lists.item(41, 101).await.unwrap().unwrap().is_watched);
    assert_eq!(position(&lists, 41).await.as_deref(), Some(receipt.applied_position.as_str()));

    assert_eq!(lists.undo_card(receipt.clone()).await.unwrap(), UndoOutcome::Restored);
    assert!(!lists.item(41, 101).await.unwrap().unwrap().is_watched);
    assert_eq!(position(&lists, 41).await, original);
    assert_eq!(lists.undo_card(receipt).await.unwrap(), UndoOutcome::Unavailable);
}

#[tokio::test]
async fn card_skip_leaves_items_unwatched_and_rejects_stale_or_newer_undo() {
    let lists = lists().await;
    assert!(matches!(lists.rotate_card(rotate(999_999, CardAction::Watched)).await.unwrap(), RotateOutcome::Stale));

    let RotateOutcome::Applied(RotatedCard { receipt, .. }) =
        lists.rotate_card(rotate(101, CardAction::Skip)).await.unwrap()
    else {
        panic!("expected applied skip");
    };
    assert!(!lists.item(41, 101).await.unwrap().unwrap().is_watched);
    assert_eq!(lists.undo_card(receipt).await.unwrap(), UndoOutcome::Restored);

    let RotateOutcome::Applied(RotatedCard { receipt: second, .. }) =
        lists.rotate_card(rotate(101, CardAction::Skip)).await.unwrap()
    else {
        panic!("expected second skip");
    };
    assert!(matches!(lists.rotate_card(rotate(101, CardAction::Watched)).await.unwrap(), RotateOutcome::Applied(_)));
    assert_eq!(lists.undo_card(second).await.unwrap(), UndoOutcome::Unavailable);
    assert!(lists.item(41, 101).await.unwrap().unwrap().is_watched);
}

fn post(uri: &str, content_type: &str, htmx: bool, body: String) -> Request<Body> {
    let mut request = Request::builder().method("POST").uri(uri).header("content-type", content_type);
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
    let lists = lists().await;
    stamp(&lists, 41, "2000-01-01 00:00:00", None).await;
    let app = janus_v2::database_router(lists.0.clone());

    let paused =
        app.clone().oneshot(post("/watchlists/41/pause", "application/json", false, "{}".into())).await.unwrap();
    assert_eq!(paused.status(), axum::http::StatusCode::OK);
    let paused_body: Json = serde_json::from_str(&text(paused).await).unwrap();
    assert_eq!(paused_body["code"], "paused");
    assert!(paused_at(&lists, 41).await.is_some());

    let skipped =
        app.clone().oneshot(post("/watchlists/41/skip", "application/json", false, "{}".into())).await.unwrap();
    assert_eq!(skipped.status(), axum::http::StatusCode::CONFLICT);
    let skipped_body: Json = serde_json::from_str(&text(skipped).await).unwrap();
    assert_eq!(skipped_body["message"], "Paused watchlists cannot be skipped.");

    let missing =
        app.clone().oneshot(post("/watchlists/999999/resume", "application/json", false, "{}".into())).await.unwrap();
    assert_eq!(missing.status(), axum::http::StatusCode::NOT_FOUND);

    let resumed = app.oneshot(post("/watchlists/41/resume", "application/json", false, "{}".into())).await.unwrap();
    assert_eq!(resumed.status(), axum::http::StatusCode::OK);
    assert_eq!(paused_at(&lists, 41).await, None);
}

#[tokio::test]
async fn watch_now_lists_eligible_cards_and_browse_keeps_pause() {
    let lists = lists().await;
    let app = janus_v2::database_router(lists.0.clone());
    let watch_now =
        text(app.clone().oneshot(Request::builder().uri("/").body(Body::empty()).unwrap()).await.unwrap()).await;
    assert!(watch_now.contains("<h1 class=\"home-title\">Watch Now</h1>"));
    assert!(watch_now.contains("/watchlists/41/menu?surface=watch-now"));
    assert!(!watch_now.contains("ΟΣ"));

    let watch_now_menu = text(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/watchlists/41/menu?surface=watch-now&menuId=card-menu-41-watch-now-system-tv")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(watch_now_menu.contains("Move to back of rotation"));

    let browse_menu = text(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/watchlists/41/menu?surface=browse&menuId=card-menu-41-browse")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(browse_menu.contains("Pause watchlist") && browse_menu.contains("Delete watchlist"));

    let invalid_surface = app
        .oneshot(Request::builder().uri("/watchlists/41/menu?surface=unknown").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(invalid_surface.status(), axum::http::StatusCode::BAD_REQUEST);
}
