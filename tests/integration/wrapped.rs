use crate::common::{TempDb, body, empty_memory_db, seeded_memory_db};
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use chrono::FixedOffset;
use janus_v2::{
    CardAction, ItemFieldUpdates, ItemTitle, MergeInput, MergeInputTarget, MergeOutcome, MergeRequest, RotateCard,
    RotateOutcome, SetWatched, UndoOutcome, WatchlistItemChanges, Watchlists,
    wrapped::{
        ConsumptionEventType as EventType, EventTimestamp, WrappedOrigin, current_local_year, freeze_wrapped_year,
        load_all_events, load_wrapped_year, local_timezone_offset,
    },
};
use sea_orm::{ConnectOptions, ConnectionTrait, Database, DbBackend, Statement};
use serde_json::Value;
use tower::ServiceExt;

async fn watch_at(lists: &Watchlists, wl: i64, id: i64, recency: bool, ts: &str) {
    let cmd =
        SetWatched { item_id: id, is_watched: true, update_watchlist_recency: recency, expect_watchlist_id: Some(wl) };
    lists.set_watched_at(cmd, EventTimestamp::At(ts.into())).await.unwrap();
}

async fn get_body(app: &Router, uri: &str, hdr: Option<(&str, &str)>) -> (StatusCode, String) {
    let req =
        hdr.into_iter().fold(Request::builder().uri(uri), |b, (k, v)| b.header(k, v)).body(Body::empty()).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    (res.status(), body(res).await)
}

#[tokio::test]
async fn quiet_watch_keeps_rotation_separate_and_back_catalog_is_excluded() {
    let db = seeded_memory_db().await;
    let lists = Watchlists(db.clone());
    let before = lists.record(41).await.unwrap().unwrap().last_watched_at;
    watch_at(&lists, 41, 101, false, "2026-06-15T18:00:00Z").await;
    assert_eq!(before, lists.record(41).await.unwrap().unwrap().last_watched_at);

    let req = Request::builder()
        .method("POST")
        .uri("/watchlists/41/items/103/watched")
        .header("accept", "application/json")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from("isWatched=true&updateWatchlistRecency=false&backCatalog=true"))
        .unwrap();
    assert_eq!(janus_v2::database_router(db.clone()).oneshot(req).await.unwrap().status(), StatusCode::OK);

    let evs = load_all_events(&db).await.unwrap();
    assert_eq!((evs.len(), evs[0].occurred_at.is_some(), evs[1].occurred_at.as_deref()), (3, true, None));
    assert_eq!((evs[2].event_type, evs[2].occurred_at.as_deref()), (EventType::WatchlistCompleted, None));
    let r = load_wrapped_year(&db, 2026, FixedOffset::east_opt(0).unwrap()).await.unwrap().report;
    assert_eq!((r.total_items, r.items[0].title.as_str(), r.completed_watchlists.len()), (1, "Opening <script>", 0));
}

#[tokio::test]
async fn ecst_snapshots_preserve_history_across_edits_merges_and_deletes() {
    let db = seeded_memory_db().await;
    let lists = Watchlists(db.clone());
    watch_at(&lists, 41, 101, true, "2026-04-10T20:00:00Z").await;
    let patch = ItemFieldUpdates { title: Some(ItemTitle::parse("Renamed").unwrap()), ..Default::default() };
    lists.edit_watchlist_item(WatchlistItemChanges::new(41, 101, patch).unwrap()).await.unwrap();
    let target = MergeInputTarget::Existing(42);
    let merge = MergeRequest::try_from(MergeInput { source_watchlist_ids: vec![41], target }).unwrap();
    assert!(matches!(lists.merge(merge).await.unwrap(), MergeOutcome::Merged { .. }));
    lists.delete_watchlist(42).await.unwrap();

    let r = load_wrapped_year(&db, 2026, FixedOffset::east_opt(0).unwrap()).await.unwrap().report;
    let it = &r.items[0];
    assert_eq!(
        (r.total_items, it.title.as_str(), it.watchlist_name.as_str()),
        (1, "Opening <script>", "Café 東京 <collection>")
    );
}

#[tokio::test]
async fn rotate_card_and_undo_card_use_append_only_compensating_events() {
    let db = empty_memory_db().await;
    db.execute_unprepared("INSERT INTO watchlists (id, name, item_order_mode) VALUES (1, 'Short List', 'release');
        INSERT INTO watchlist_items (id, watchlist_id, tmdb_id, source, media_type, title, release_date, runtime, is_watched, added_at)
        VALUES (10, 1, 'm-10', 'tmdb', 'movie', 'Arrival', '2016-11-11', 116, 0, '2025-01-01 00:00:00');").await.unwrap();
    let (lists, offset) = (Watchlists(db.clone()), local_timezone_offset());
    let year = current_local_year(offset);

    let cmd = |action| RotateCard { watchlist_id: 1, item_id: 10, action };
    let RotateOutcome::Applied(sk) = lists.rotate_card(cmd(CardAction::Skip)).await.unwrap() else { panic!() };
    assert_eq!(lists.undo_card(sk.receipt).await.unwrap(), UndoOutcome::Restored);
    let RotateOutcome::Applied(w) = lists.rotate_card(cmd(CardAction::Watched)).await.unwrap() else { panic!() };
    let during = load_wrapped_year(&db, year, offset).await.unwrap().report;
    assert_eq!((during.total_items, during.completed_watchlists.len()), (1, 1));
    assert_eq!(lists.undo_card(w.receipt).await.unwrap(), UndoOutcome::Restored);

    let types: Vec<_> = load_all_events(&db).await.unwrap().into_iter().map(|e| e.event_type).collect();
    use EventType::*;
    let expected =
        [WatchlistSkipped, WatchlistSkipUndone, ItemWatched, WatchlistCompleted, ItemUnwatched, WatchlistUncompleted];
    assert_eq!(types, expected);
    let after = load_wrapped_year(&db, year, offset).await.unwrap().report;
    assert_eq!((after.total_items, after.completed_watchlists.len()), (0, 0));
}

#[tokio::test]
async fn pause_resume_and_frozen_past_year_snapshot_work_end_to_end() {
    let db = empty_memory_db().await;
    db.execute_unprepared("INSERT INTO watchlists (id, name, item_order_mode) VALUES (1, '2025 Queue', 'release');
        INSERT INTO watchlist_items (id, watchlist_id, tmdb_id, source, media_type, title, release_date, runtime, is_watched, added_at)
        VALUES (10, 1, 'm-10', 'tmdb', 'movie', 'Blade Runner', '1982-06-25', 117, 0, '2024-06-01 00:00:00'),
               (11, 1, 'm-11', 'tmdb', 'movie', 'Alien', '1979-05-25', 117, 0, '2024-06-01 00:00:00');").await.unwrap();
    let (lists, utc) = (Watchlists(db.clone()), FixedOffset::east_opt(0).unwrap());

    lists.pause_watchlist(1).await.unwrap();
    lists.pause_watchlist(1).await.unwrap();
    lists.resume_watchlist(1).await.unwrap();
    let evs = load_all_events(&db).await.unwrap();
    let count = |k| evs.iter().filter(|e| e.event_type == k).count();
    assert_eq!((count(EventType::WatchlistPaused), count(EventType::WatchlistResumed)), (1, 1));

    watch_at(&lists, 1, 10, false, "2025-08-15T20:00:00Z").await;
    let live = load_wrapped_year(&db, 2025, utc).await.unwrap();
    assert_eq!((live.report.origin, live.can_freeze, live.report.total_items), (WrappedOrigin::Live, true, 1));
    assert!(freeze_wrapped_year(&db, 2025, utc).await.unwrap().origin.is_frozen());
    watch_at(&lists, 1, 11, false, "2025-09-15T20:00:00Z").await;
    let frozen = load_wrapped_year(&db, 2025, utc).await.unwrap().report;
    assert_eq!((frozen.origin.is_frozen(), frozen.total_items), (true, 1));
}

#[tokio::test]
async fn wrapped_http_martini_glass_htmx_filters_and_json_contracts() {
    let db = empty_memory_db().await;
    db.execute_unprepared("INSERT INTO watchlists (id, name, item_order_mode) VALUES (1, 'Cinema 2026', 'release'), (2, 'Books 2026', 'release');
        INSERT INTO watchlist_items (id, watchlist_id, tmdb_id, source, media_type, title, release_date, runtime, is_watched, added_at)
        VALUES (1, 1, 'm-1', 'tmdb', 'movie', 'Parasite', '2019-05-30', 132, 0, '2025-01-10 00:00:00'),
               (2, 1, 'm-2', 'tmdb', 'movie', 'Past Lives', '2023-06-02', 106, 0, '2026-01-05 00:00:00'),
               (3, 2, 'b-1', 'google_books', 'book', 'Dune', '1965-08-01', NULL, 0, '2026-02-01 00:00:00');").await.unwrap();
    let lists = Watchlists(db.clone());
    for (wl, id, ts) in [(1, 1, "2026-02-14T20:00:00Z"), (1, 2, "2026-05-03T20:00:00Z"), (2, 3, "2026-07-20T20:00:00Z")]
    {
        watch_at(&lists, wl, id, true, ts).await;
    }
    lists.skip_watchlist(2).await.unwrap();
    lists.skip_watchlist(2).await.unwrap();
    let sql =
        "UPDATE consumption_events SET occurred_at = '2026-06-01T12:00:00Z' WHERE event_type = 'watchlist_skipped'";
    db.execute_raw(Statement::from_string(DbBackend::Sqlite, sql)).await.unwrap();

    let app = janus_v2::database_router(db);
    let idx = app.clone().oneshot(Request::builder().uri("/wrapped?tz=0").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(idx.status(), StatusCode::SEE_OTHER);
    assert!(idx.headers()[header::LOCATION].to_str().unwrap().starts_with("/wrapped/"));

    let (st, html) = get_body(&app, "/wrapped/2026?tz=0", None).await;
    assert_eq!(st, StatusCode::OK);
    for needle in [
        "Janus End",
        r#"aria-roledescription="carousel""#,
        r#"aria-roledescription="slide""#,
        r#"id="wrapped-breakdown""#,
        "Parasite",
        "Cinema 2026",
        janus_v2::asset_url("wrapped.css").unwrap(),
        janus_v2::asset_url("wrapped-deck.js").unwrap(),
    ] {
        assert!(html.contains(needle), "missing {needle}");
    }
    assert!(!html.contains("Wrapped"));
    let (_, frag) = get_body(&app, "/wrapped/2026?tz=0&medium=book", Some(("hx-request", "true"))).await;
    assert!(frag.starts_with(r#"<div id="wrapped-breakdown""#) && frag.contains("Dune") && !frag.contains("Parasite"));
    let (_, raw_json) = get_body(&app, "/wrapped/2026?tz=0&q=parasite", Some(("accept", "application/json"))).await;
    let p: Value = serde_json::from_str(&raw_json).unwrap();
    assert_eq!(
        (
            p["report"]["year"].as_i64(),
            p["report"]["totalItems"].as_i64(),
            p["report"]["screenRuntimeMinutes"].as_i64()
        ),
        (Some(2026), Some(3), Some(238))
    );
    assert_eq!(
        (p["filteredItems"].as_array().unwrap().len(), p["filteredItems"][0]["title"].as_str()),
        (1, Some("Parasite"))
    );
    assert_eq!((p["pagination"]["page"].as_u64(), p["pagination"]["hasMore"].as_bool()), (Some(1), Some(false)));
    assert_eq!(get_body(&app, "/wrapped/nope", None).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn poster_wall_paginates_large_years_for_html_htmx_append_and_json() {
    let db = empty_memory_db().await;
    db.execute_unprepared("INSERT INTO watchlists (id, name, item_order_mode) VALUES (1, 'Big Year', 'release');")
        .await
        .unwrap();
    let total = janus_v2::wrapped::POSTER_WALL_PAGE_SIZE + 7;
    let mut sql = String::from(
        "INSERT INTO consumption_events (event_type, recorded_at, occurred_at, watchlist_id, watchlist_name, item_id, canonical_work_key, source, external_id, media_type, title) VALUES ",
    );
    for i in 1..=total {
        if i > 1 {
            sql.push(',');
        }
        sql.push_str(&format!(
            "('item_watched','2026-06-01T12:00:00Z','2026-06-01T12:00:00Z',1,'Big Year',{i},'tmdb:movie:{i}','tmdb','{i}','movie','Film {i}')"
        ));
    }
    db.execute_unprepared(&sql).await.unwrap();

    let app = janus_v2::database_router(db);
    let (st, page1) = get_body(&app, "/wrapped/2026?tz=0", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(page1.matches("wrapped-poster-tile").count(), janus_v2::wrapped::POSTER_WALL_PAGE_SIZE);
    assert!(page1.contains(r#"id="wrapped-wall-more""#) && page1.contains("page=2") && page1.contains("(7 left)"));

    let (st2, chunk2) = get_body(&app, "/wrapped/2026?tz=0&page=2&append=1", Some(("hx-request", "true"))).await;
    assert_eq!(st2, StatusCode::OK);
    assert_eq!(chunk2.matches("wrapped-poster-tile").count(), 7);
    assert!(!chunk2.contains(r#"id="wrapped-wall-more""#) && !chunk2.contains(r#"id="wrapped-breakdown""#));

    let (_, raw_json) = get_body(&app, "/wrapped/2026?tz=0&page=2", Some(("accept", "application/json"))).await;
    let payload: Value = serde_json::from_str(&raw_json).unwrap();
    assert_eq!(
        (
            payload["filteredItems"].as_array().unwrap().len(),
            payload["pagination"]["page"].as_u64(),
            payload["pagination"]["totalItems"].as_u64(),
            payload["pagination"]["totalPages"].as_u64(),
            payload["pagination"]["hasMore"].as_bool(),
        ),
        (7, Some(2), Some(total as u64), Some(2), Some(false))
    );
}

#[tokio::test]
async fn legacy_database_upgrade_backfills_current_and_prior_year_activity() {
    let fixture = TempDb::empty();
    let path = fixture.0.clone();
    let mut opts = ConnectOptions::new("sqlite::memory:");
    opts.max_connections(1)
        .min_connections(1)
        .map_sqlx_sqlite_opts(move |o| o.filename(&path).in_memory(false).create_if_missing(true).foreign_keys(true));
    let raw = Database::connect(opts).await.unwrap();
    raw.execute_unprepared(include_str!("../../src/database/baseline.sql")).await.unwrap();
    raw.execute_unprepared("
        INSERT INTO watchlists (id, name, last_watched_at, paused_at, item_order_mode) VALUES
            (1, '2026 Cinema', '2026-06-15 20:00:00.000', NULL, 'release'),
            (2, 'Carryover Show', '2026-04-10 19:00:00.000', '2026-05-01 12:00:00', 'release'),
            (3, '2025 Finished', '2025-11-20 20:00:00.000', NULL, 'release');
        INSERT INTO watchlist_items (id, watchlist_id, tmdb_id, source, media_type, title, parent_id, parent_title, release_date, runtime, is_watched, added_at) VALUES
            (1, 1, 'm-1', 'tmdb', 'movie', 'Anora', NULL, NULL, '2024-10-18', 139, 1, '2026-02-10 12:00:00'),
            (2, 1, 'm-2', 'tmdb', 'movie', 'Sinners', NULL, NULL, '2025-04-18', 137, 1, '2026-05-01 12:00:00'),
            (3, 2, 'ep-1', 'tmdb', 'episode', 'Pilot', 's-1', 'Pluribus', '2025-11-01', 55, 1, '2025-12-01 10:00:00'),
            (4, 2, 'ep-2', 'tmdb', 'episode', 'Next', 's-1', 'Pluribus', '2025-11-08', 55, 0, '2025-12-01 10:00:00'),
            (5, 3, 'm-3', 'tmdb', 'movie', 'Dune', NULL, NULL, '2021-10-22', 155, 1, '2025-09-01 12:00:00');
    ").await.unwrap();
    raw.close().await.unwrap();

    let (db, utc) = (fixture.open().await, FixedOffset::east_opt(0).unwrap());
    let r26 = load_wrapped_year(&db, 2026, utc).await.unwrap().report;
    assert_eq!((r26.total_items, r26.screen_runtime_minutes, r26.completed_watchlists.len()), (3, 331, 1));
    assert_eq!(r26.completed_watchlists[0].watchlist_name, "2026 Cinema");
    assert_eq!(r26.flow.rotation.as_ref().unwrap().total_pauses, 1);
    assert_eq!(r26.flow.longest_cycle_time.as_ref().unwrap().item.title, "Pilot");
    let r25 = load_wrapped_year(&db, 2025, utc).await.unwrap().report;
    assert_eq!((r25.total_items, r25.items[0].title.as_str(), r25.completed_watchlists.len()), (1, "Dune", 1));

    let unwatch =
        SetWatched { item_id: 1, is_watched: false, update_watchlist_recency: false, expect_watchlist_id: Some(1) };
    Watchlists(db.clone()).set_watched(unwatch).await.unwrap();
    let after = load_wrapped_year(&db, 2026, utc).await.unwrap().report;
    assert_eq!((after.total_items, after.completed_watchlists.len()), (2, 0));
}

#[tokio::test]
async fn wrapped_cache_etag_revalidates_and_invalidates_on_write_and_filters_shows() {
    let db = empty_memory_db().await;
    db.execute_unprepared("INSERT INTO watchlists (id, name, item_order_mode) VALUES (1, 'Shows', 'release');
        INSERT INTO watchlist_items (id, watchlist_id, tmdb_id, source, media_type, title, parent_id, parent_title, release_date, runtime, is_watched, added_at)
        VALUES (1, 1, 'ep-1', 'tmdb', 'episode', 'Pilot', 's-1', 'Severance', '2022-02-18', 55, 0, '2026-01-01 00:00:00'),
               (2, 1, 'ep-2', 'tmdb', 'episode', 'Finale', 's-2', 'Andor', '2022-09-21', 50, 0, '2026-01-01 00:00:00');")
        .await
        .unwrap();
    let lists = Watchlists(db.clone());
    watch_at(&lists, 1, 1, false, "2026-03-10T20:00:00Z").await;

    let app = janus_v2::database_router(db.clone());
    let first =
        app.clone().oneshot(Request::builder().uri("/wrapped/2026?tz=0").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    let etag1 = first.headers()[header::ETAG].to_str().unwrap().to_owned();
    let html1 = body(first).await;
    assert!(html1.contains("Severance") && !html1.contains("Andor"));

    let cached_304 = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/wrapped/2026?tz=0")
                .header(header::IF_NONE_MATCH, &etag1)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cached_304.status(), StatusCode::NOT_MODIFIED);

    watch_at(&lists, 1, 2, false, "2026-04-10T20:00:00Z").await;
    let after_write = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/wrapped/2026?tz=0")
                .header(header::IF_NONE_MATCH, &etag1)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(after_write.status(), StatusCode::OK);
    let etag2 = after_write.headers()[header::ETAG].to_str().unwrap().to_owned();
    assert_ne!(etag1, etag2);
    let html2 = body(after_write).await;
    assert!(html2.contains("Severance") && html2.contains("Andor"));

    let (_, filtered) = get_body(&app, "/wrapped/2026?tz=0&q=nonexistent", Some(("hx-request", "true"))).await;
    assert!(filtered.contains("No matches.") && !filtered.contains("Severance") && !filtered.contains("Andor"));
}

#[tokio::test]
async fn stored_non_utc_offset_crosses_year_boundary_accurately() {
    let db = empty_memory_db().await;
    db.execute_unprepared("INSERT INTO watchlists (id, name, item_order_mode) VALUES (1, 'TZ List', 'release');
        INSERT INTO watchlist_items (id, watchlist_id, tmdb_id, source, media_type, title, release_date, runtime, is_watched, added_at)
        VALUES (1, 1, 'm-1', 'tmdb', 'movie', 'Boundary Film', '2024-01-01', 100, 0, '2025-12-01 00:00:00');")
        .await
        .unwrap();
    watch_at(&Watchlists(db.clone()), 1, 1, false, "2026-01-02T00:30:00+14:00").await;

    let viewer = FixedOffset::west_opt(11 * 3600).unwrap();
    let loaded = load_wrapped_year(&db, 2025, viewer).await.unwrap();
    assert_eq!(loaded.report.total_items, 1);
    assert_eq!(loaded.report.items[0].title, "Boundary Film");
    assert!(loaded.available_years.contains(&2025));
}
