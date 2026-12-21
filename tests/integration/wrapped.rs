use crate::common::{body, empty_memory_db, seeded_memory_db};
use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use chrono::FixedOffset;
use janus_v2::{
    CardAction, ItemFieldUpdates, ItemTitle, MergeInput, MergeInputTarget, MergeOutcome, MergeRequest, RotateCard,
    RotateOutcome, SetWatched, UndoOutcome, WatchlistItemChanges, Watchlists,
    wrapped::{
        ConsumptionEventType, EventTimestamp, WrappedOrigin, current_local_year, freeze_wrapped_year, load_all_events,
        load_wrapped_year, local_timezone_offset,
    },
};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::Value;
use tower::ServiceExt;

#[tokio::test]
async fn quiet_watch_records_event_without_touching_rotation_position_and_back_catalog_is_excluded() {
    let database = seeded_memory_db().await;
    let lists = Watchlists(database.clone());
    let before = lists.record(41).await.unwrap().unwrap().last_watched_at;

    // Quiet watch (recency disabled) still appends item_watched to the consumption log.
    lists
        .set_watched_at(
            SetWatched {
                item_id: 101,
                is_watched: true,
                update_watchlist_recency: false,
                expect_watchlist_id: Some(41),
            },
            EventTimestamp::At("2026-06-15T18:00:00Z".into()),
        )
        .await
        .unwrap();
    let after = lists.record(41).await.unwrap().unwrap().last_watched_at;
    assert_eq!(before, after, "quiet watch must keep rotation position strictly separate");

    // Back-catalog checkoff via HTTP form (`backCatalog=true`) records recorded_at with occurred_at = NULL so it does not pollute 2026.
    let app = janus_v2::database_router(database.clone());
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/103/watched")
                .header("accept", "application/json")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("isWatched=true&updateWatchlistRecency=false&backCatalog=true"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let events = load_all_events(&database).await.unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].event_type, ConsumptionEventType::ItemWatched);
    assert!(events[0].occurred_at.is_some());
    assert_eq!(events[1].event_type, ConsumptionEventType::ItemWatched);
    assert_eq!(events[1].occurred_at, None);
    assert_eq!(events[2].event_type, ConsumptionEventType::WatchlistCompleted);
    assert_eq!(events[2].occurred_at, None);

    let utc = FixedOffset::east_opt(0).unwrap();
    let loaded = load_wrapped_year(&database, 2026, utc).await.unwrap();
    assert_eq!(loaded.report.grain.total_items, 1);
    assert_eq!(loaded.report.items[0].title, "Opening <script>");
    assert!(
        loaded.report.completed_watchlists.is_empty(),
        "back-catalog completion must not pollute 2026 completed watchlists"
    );
}

#[tokio::test]
async fn ecst_snapshots_preserve_history_across_edits_merges_and_deletes() {
    let database = seeded_memory_db().await;
    let lists = Watchlists(database.clone());

    lists
        .set_watched_at(
            SetWatched {
                item_id: 101,
                is_watched: true,
                update_watchlist_recency: true,
                expect_watchlist_id: Some(41),
            },
            EventTimestamp::At("2026-04-10T20:00:00Z".into()),
        )
        .await
        .unwrap();

    // 1. Edit the item metadata permanently.
    let changes = WatchlistItemChanges::new(
        41,
        101,
        ItemFieldUpdates { title: Some(ItemTitle::parse("Renamed Completely").unwrap()), ..Default::default() },
    )
    .unwrap();
    lists.edit_watchlist_item(changes).await.unwrap();

    // 2. Merge watchlist 41 into watchlist 42 (deleting watchlist 41).
    let merge =
        MergeRequest::try_from(MergeInput { source_watchlist_ids: vec![41], target: MergeInputTarget::Existing(42) })
            .unwrap();
    assert!(matches!(lists.merge(merge).await.unwrap(), MergeOutcome::Merged { .. }));

    // 3. Delete the merged target watchlist 42 as well.
    lists.delete_watchlist(42).await.unwrap();

    let utc = FixedOffset::east_opt(0).unwrap();
    let loaded = load_wrapped_year(&database, 2026, utc).await.unwrap();
    assert_eq!(loaded.report.grain.total_items, 1);
    assert_eq!(loaded.report.items[0].title, "Opening <script>");
    assert_eq!(loaded.report.items[0].watchlist_name, "Café 東京 <collection>");
}

#[tokio::test]
async fn rotate_card_and_undo_card_use_append_only_compensating_events() {
    let database = empty_memory_db().await;
    database
        .execute_unprepared(
            "INSERT INTO watchlists (id, name, item_order_mode) VALUES (1, 'Short List', 'release');
             INSERT INTO watchlist_items (id, watchlist_id, tmdb_id, source, media_type, title, release_date, runtime, is_watched, added_at)
             VALUES (10, 1, 'm-10', 'tmdb', 'movie', 'Arrival', '2016-11-11', 116, 0, '2025-01-01 00:00:00');",
        )
        .await
        .unwrap();
    let lists = Watchlists(database.clone());
    let year = current_local_year(local_timezone_offset());

    // Skip then undo skip.
    let RotateOutcome::Applied(skipped) =
        lists.rotate_card(RotateCard { watchlist_id: 1, item_id: 10, action: CardAction::Skip }).await.unwrap()
    else {
        panic!("expected skip to apply");
    };
    assert_eq!(lists.undo_card(skipped.receipt).await.unwrap(), UndoOutcome::Restored);

    // Watch the sole item (completes watchlist!) then undo watch.
    let RotateOutcome::Applied(watched) =
        lists.rotate_card(RotateCard { watchlist_id: 1, item_id: 10, action: CardAction::Watched }).await.unwrap()
    else {
        panic!("expected watch to apply");
    };
    let during = load_wrapped_year(&database, year, local_timezone_offset()).await.unwrap();
    assert_eq!(during.report.grain.total_items, 1);
    assert_eq!(during.report.completed_watchlists.len(), 1);
    assert_eq!(during.report.completed_watchlists[0].watchlist_name, "Short List");

    assert_eq!(lists.undo_card(watched.receipt).await.unwrap(), UndoOutcome::Restored);

    // Append-only log has all 6 rows (skip, skip_undone, watch, completed, unwatch, uncompleted).
    let events = load_all_events(&database).await.unwrap();
    assert_eq!(events.len(), 6);
    assert_eq!(events[0].event_type, ConsumptionEventType::WatchlistSkipped);
    assert_eq!(events[1].event_type, ConsumptionEventType::WatchlistSkipUndone);
    assert_eq!(events[2].event_type, ConsumptionEventType::ItemWatched);
    assert_eq!(events[3].event_type, ConsumptionEventType::WatchlistCompleted);
    assert_eq!(events[4].event_type, ConsumptionEventType::ItemUnwatched);
    assert_eq!(events[5].event_type, ConsumptionEventType::WatchlistUncompleted);

    let after_undo = load_wrapped_year(&database, year, local_timezone_offset()).await.unwrap();
    assert_eq!(after_undo.report.grain.total_items, 0);
    assert!(after_undo.report.completed_watchlists.is_empty());
    assert!(after_undo.report.flow.rotation.is_none());
}

#[tokio::test]
async fn pause_resume_and_frozen_past_year_snapshot_work_end_to_end() {
    let database = empty_memory_db().await;
    database
        .execute_unprepared(
            "INSERT INTO watchlists (id, name, item_order_mode) VALUES (1, '2025 Queue', 'release');
             INSERT INTO watchlist_items (id, watchlist_id, tmdb_id, source, media_type, title, release_date, runtime, is_watched, added_at)
             VALUES
               (10, 1, 'm-10', 'tmdb', 'movie', 'Blade Runner', '1982-06-25', 117, 0, '2024-06-01 00:00:00'),
               (11, 1, 'm-11', 'tmdb', 'movie', 'Alien', '1979-05-25', 117, 0, '2024-06-01 00:00:00');",
        )
        .await
        .unwrap();
    let lists = Watchlists(database.clone());
    let utc = FixedOffset::east_opt(0).unwrap();

    // Pause twice -> only 1 paused event; resume -> 1 resumed event.
    lists.pause_watchlist(1).await.unwrap();
    lists.pause_watchlist(1).await.unwrap();
    lists.resume_watchlist(1).await.unwrap();
    let lifecycle_events = load_all_events(&database).await.unwrap();
    assert_eq!(lifecycle_events.iter().filter(|e| e.event_type == ConsumptionEventType::WatchlistPaused).count(), 1);
    assert_eq!(lifecycle_events.iter().filter(|e| e.event_type == ConsumptionEventType::WatchlistResumed).count(), 1);

    // Watch one item in 2025, verify live report, then freeze 2025.
    lists
        .set_watched_at(
            SetWatched { item_id: 10, is_watched: true, update_watchlist_recency: false, expect_watchlist_id: Some(1) },
            EventTimestamp::At("2025-08-15T20:00:00Z".into()),
        )
        .await
        .unwrap();
    let live_2025 = load_wrapped_year(&database, 2025, utc).await.unwrap();
    assert_eq!(live_2025.report.origin, WrappedOrigin::Live);
    assert!(live_2025.can_freeze);
    assert_eq!(live_2025.report.grain.total_items, 1);

    let frozen = freeze_wrapped_year(&database, 2025, utc).await.unwrap();
    assert!(frozen.origin.is_frozen());

    // Even if another 2025 event is backfilled later, the frozen snapshot stays immutable until explicitly refreshed.
    lists
        .set_watched_at(
            SetWatched { item_id: 11, is_watched: true, update_watchlist_recency: false, expect_watchlist_id: Some(1) },
            EventTimestamp::At("2025-09-15T20:00:00Z".into()),
        )
        .await
        .unwrap();
    let cached_2025 = load_wrapped_year(&database, 2025, utc).await.unwrap();
    assert!(cached_2025.report.origin.is_frozen());
    assert_eq!(cached_2025.report.grain.total_items, 1);
}

#[tokio::test]
async fn wrapped_http_martini_glass_htmx_filters_and_json_contracts() {
    let database = empty_memory_db().await;
    database
        .execute_unprepared(
            "INSERT INTO watchlists (id, name, item_order_mode) VALUES (1, 'Cinema 2026', 'release'), (2, 'Books 2026', 'release');
             INSERT INTO watchlist_items (id, watchlist_id, tmdb_id, source, media_type, title, release_date, runtime, is_watched, added_at)
             VALUES
               (1, 1, 'm-1', 'tmdb', 'movie', 'Parasite', '2019-05-30', 132, 0, '2025-01-10 00:00:00'),
               (2, 1, 'm-2', 'tmdb', 'movie', 'Past Lives', '2023-06-02', 106, 0, '2026-01-05 00:00:00'),
               (3, 2, 'b-1', 'google_books', 'book', 'Dune', '1965-08-01', NULL, 0, '2026-02-01 00:00:00');",
        )
        .await
        .unwrap();
    let lists = Watchlists(database.clone());
    lists
        .set_watched_at(
            SetWatched { item_id: 1, is_watched: true, update_watchlist_recency: true, expect_watchlist_id: Some(1) },
            EventTimestamp::At("2026-02-14T20:00:00Z".into()),
        )
        .await
        .unwrap();
    lists
        .set_watched_at(
            SetWatched { item_id: 2, is_watched: true, update_watchlist_recency: true, expect_watchlist_id: Some(1) },
            EventTimestamp::At("2026-05-03T20:00:00Z".into()),
        )
        .await
        .unwrap();
    lists
        .set_watched_at(
            SetWatched { item_id: 3, is_watched: true, update_watchlist_recency: true, expect_watchlist_id: Some(2) },
            EventTimestamp::At("2026-07-20T20:00:00Z".into()),
        )
        .await
        .unwrap();
    // Add 2 skips on watchlist 2 to trigger rotation pulse too.
    lists.skip_watchlist(2).await.unwrap();
    lists.skip_watchlist(2).await.unwrap();
    // Stamp those skips into 2026 explicitly for deterministic year bucketing.
    database
        .execute_raw(Statement::from_string(
            DbBackend::Sqlite,
            "UPDATE consumption_events SET occurred_at = '2026-06-01T12:00:00Z' WHERE event_type = 'watchlist_skipped'"
                .to_owned(),
        ))
        .await
        .unwrap();

    let app = janus_v2::database_router(database);

    // 1. /wrapped redirects to current year for browsers.
    let index_res =
        app.clone().oneshot(Request::builder().uri("/wrapped?tz=0").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(index_res.status(), StatusCode::SEE_OTHER);
    assert!(index_res.headers()[header::LOCATION].to_str().unwrap().starts_with("/wrapped/"));

    // 2. Full page renders Martini Glass carousel + breakdown + route-only assets.
    let page_res =
        app.clone().oneshot(Request::builder().uri("/wrapped/2026?tz=0").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(page_res.status(), StatusCode::OK);
    let html = body(page_res).await;
    assert!(html.contains(r#"aria-roledescription="carousel""#));
    assert!(html.contains(r#"aria-roledescription="slide""#));
    assert!(html.contains("id=\"wrapped-breakdown\""));
    assert!(html.contains("Parasite"));
    assert!(html.contains("Cinema 2026"));
    assert!(html.contains(janus_v2::asset_url("wrapped.css").unwrap()));
    assert!(html.contains(janus_v2::asset_url("wrapped-deck.js").unwrap()));

    // 3. HTMX filter request returns only #wrapped-breakdown filtered to books.
    let htmx_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/wrapped/2026?tz=0&medium=book")
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(htmx_res.status(), StatusCode::OK);
    let frag = body(htmx_res).await;
    assert!(frag.starts_with(r#"<div id="wrapped-breakdown""#));
    assert!(frag.contains("Dune"));
    assert!(!frag.contains("Parasite"));

    // 4. JSON content negotiation returns structured report + filtered lists.
    let json_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/wrapped/2026?tz=0&q=parasite")
                .header("accept", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(json_res.status(), StatusCode::OK);
    let payload: Value = serde_json::from_str(&body(json_res).await).unwrap();
    assert_eq!(payload["report"]["year"], 2026);
    assert_eq!(payload["report"]["grain"]["movies"], 2);
    assert_eq!(payload["report"]["grain"]["books"], 1);
    assert_eq!(payload["report"]["grain"]["screenRuntimeMinutes"], 238);
    assert_eq!(payload["filteredItems"].as_array().unwrap().len(), 1);
    assert_eq!(payload["filteredItems"][0]["title"], "Parasite");

    // 5. Invalid year returns 400.
    let bad_res = app.oneshot(Request::builder().uri("/wrapped/nope").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(bad_res.status(), StatusCode::BAD_REQUEST);
}
