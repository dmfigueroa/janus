use crate::common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{
    TempDb, body, install_reject_rank_trigger, mcp_session, result, rpc, schema_snapshot, seed_release_tie_breaks,
    seed_unranked_in_release, seeded_memory_db, set_release_mode,
};
use serde_json::{Value, json};
use tower::ServiceExt;

async fn switch_item_order_mode(app: &axum::Router, mode: &str) -> axum::http::Response<Body> {
    app.clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41")
                .header("content-type", "application/json")
                .body(Body::from(json!({"itemOrderMode": mode}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn web_create_and_update_json_and_htmx() {
    let database = seeded_memory_db().await;
    let schema = schema_snapshot(&database).await;
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database);

    for (payload, expected_message) in [
        (json!({"name":"   "}), "Name is required"),
        (json!({"name":"From v2","description":null}), "Invalid description."),
    ] {
        let invalid = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/watchlists")
                    .header("content-type", "application/json")
                    .body(Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            serde_json::from_str::<Value>(&body(invalid).await).unwrap(),
            json!({"success":false,"code":"validation_error","message":expected_message})
        );
    }

    let created = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists")
                .header("content-type", "application/json")
                .body(Body::from(json!({"name":"From v2","description":""}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);
    let created: Value = serde_json::from_str(&body(created).await).unwrap();
    assert_eq!(created["code"], "created");
    assert_eq!(created["watchlist"]["itemOrderMode"], "release");
    let id = created["watchlist"]["id"].as_i64().unwrap();
    let record = &lists.detail(id).await.unwrap().unwrap().watchlist.watchlist;
    assert_eq!(record.created_at.len(), 19);
    assert_eq!(record.updated_at.as_deref().unwrap().len(), 19);
    assert!(record.paused_at.is_none());
    let rotation = record.last_watched_at.as_deref().unwrap();
    assert_eq!(rotation.len(), 23);
    assert_eq!(record.rotation_entry_position.as_deref(), Some(rotation));
    assert_eq!(record.item_order_mode, janus_v2::ItemOrderMode::Release);

    let htmx_invalid = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("name=+&description=Kept&itemOrderMode=custom"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(htmx_invalid.status(), StatusCode::OK);
    let invalid_html = body(htmx_invalid).await;
    assert!(invalid_html.contains("Name is required") && invalid_html.contains("Kept</textarea"));
    assert!(!invalid_html.contains("<dialog"));

    let htmx_created = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("name=HTMX+created&description=&itemOrderMode=custom"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(htmx_created.status(), StatusCode::OK);
    assert_eq!(htmx_created.headers()["hx-reswap"], "none");
    assert!(htmx_created.headers()["hx-trigger"].to_str().unwrap().contains("watchlist-saved"));
    let notice = body(htmx_created).await;
    assert!(notice.contains("Watchlist created successfully") && notice.contains("hx-swap-oob=\"outerHTML\""));

    let before = lists.detail(41).await.unwrap().unwrap().watchlist.watchlist;
    let updated = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41")
                .header("content-type", "application/json")
                .body(Body::from(json!({"name":"Renamed v2","description":"","itemOrderMode":"release"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(updated.status(), StatusCode::OK);
    let after = lists.detail(41).await.unwrap().unwrap().watchlist.watchlist;
    assert_eq!(after.name, "Renamed v2");
    assert_eq!(after.description, None);
    assert_eq!(after.item_order_mode, janus_v2::ItemOrderMode::Release);
    assert_eq!(after.created_at, before.created_at);
    assert_ne!(after.updated_at.as_deref(), before.updated_at.as_deref());
    assert_eq!(after.last_watched_at, before.last_watched_at);

    let missing = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/99999")
                .header("content-type", "application/json")
                .body(Body::from(json!({"name":"Missing"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    let htmx_update_invalid = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("name=&description=Still+here&itemOrderMode=custom"))
                .unwrap(),
        )
        .await
        .unwrap();
    let update_invalid_html = body(htmx_update_invalid).await;
    assert!(
        update_invalid_html.contains("Name is required")
            && update_invalid_html.contains("Still here")
            && update_invalid_html.contains("aria-describedby=\"watchlist-form-error\"")
    );

    let noop = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("name=Renamed+v2&description=&itemOrderMode=release"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(noop.status(), StatusCode::OK);
    assert_eq!(noop.headers()["hx-reswap"], "none");
    assert!(body(noop).await.contains("Changes saved successfully"));
    assert_eq!(schema, schema_snapshot(&lists.0).await);
}

#[tokio::test]
async fn order_mode_round_trip_preserves_custom_ranks_and_tie_breaks() {
    let database = seeded_memory_db().await;
    seed_release_tie_breaks(&database).await;
    let schema_before = schema_snapshot(&database).await;
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database.clone());

    let initial = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(initial.watchlist.watchlist.item_order_mode, janus_v2::ItemOrderMode::Release);
    assert_eq!(initial.items.iter().map(|item| item.id).collect::<Vec<_>>(), vec![101, 104, 102, 106, 103, 105]);

    assert_eq!(switch_item_order_mode(&app, "custom").await.status(), StatusCode::OK);
    let custom = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(
        custom.items.iter().map(|item| (item.id, item.custom_rank)).collect::<Vec<_>>(),
        vec![(101, Some(1)), (104, Some(2)), (102, Some(3)), (106, Some(4)), (103, Some(5)), (105, Some(6))]
    );

    let reorder = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
                .header("content-type", "application/json")
                .body(Body::from(json!({"movedItemId":105,"referenceItemId":101,"position":"before"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reorder.status(), StatusCode::OK);
    let manual = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(manual.items[0].id, 105);
    assert_eq!(manual.items[1].id, 101);

    assert_eq!(switch_item_order_mode(&app, "release").await.status(), StatusCode::OK);
    let release = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(release.items.iter().map(|item| item.id).collect::<Vec<_>>(), vec![101, 104, 102, 106, 103, 105]);

    seed_unranked_in_release(&lists.0).await;
    assert_eq!(switch_item_order_mode(&app, "custom").await.status(), StatusCode::OK);
    let mixed_custom = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(
        mixed_custom.items.iter().map(|item| (item.id, item.custom_rank)).collect::<Vec<_>>(),
        vec![
            (105, Some(1)),
            (101, Some(2)),
            (104, Some(3)),
            (102, Some(4)),
            (106, Some(5)),
            (103, Some(6)),
            (107, Some(7)),
        ]
    );
    assert_eq!(schema_before, schema_snapshot(&database).await);

    let anchored = janus_v2::addition::add_custom_item(
        &lists,
        &janus_v2::addition::CustomItemAddition {
            watchlist_id: 41,
            title: janus_v2::ItemTitle::parse("Anchored Before Backfilled").unwrap(),
            kind: janus_v2::addition::CustomItemKind::Movie,
            release_date: None,
            draft_id: Some("anchored-before-107".to_owned()),
            insertion: Some(janus_v2::addition::InsertionIntent::Before(107)),
        },
    )
    .await;
    assert_eq!(anchored.code(), "added");
    let after_anchor = lists.detail(41).await.unwrap().unwrap();
    let anchored_item = after_anchor.items.iter().find(|item| item.tmdb_id == "anchored-before-107").unwrap();
    assert_eq!(anchored_item.custom_rank, Some(7));
    assert_eq!(after_anchor.items.iter().find(|item| item.id == 107).unwrap().custom_rank, Some(8));
}

#[tokio::test]
async fn order_mode_unranked_insert_sorts_into_release_order() {
    let database = seeded_memory_db().await;
    seed_release_tie_breaks(&database).await;
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(lists.0.clone());
    assert_eq!(switch_item_order_mode(&app, "custom").await.status(), StatusCode::OK);
    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
                .header("content-type", "application/json")
                .body(Body::from(json!({"movedItemId":105,"referenceItemId":101,"position":"before"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(switch_item_order_mode(&app, "release").await.status(), StatusCode::OK);

    seed_unranked_in_release(&lists.0).await;
    let release_with_new = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(
        release_with_new.items.iter().map(|item| item.id).collect::<Vec<_>>(),
        vec![107, 101, 104, 102, 106, 103, 105]
    );
}

#[tokio::test]
async fn open_database_handles_concurrent_reads_and_writes_without_shared_cache_deadlock() {
    let fixture = TempDb::seeded().await;
    let database = fixture.open().await;
    let lists = janus_v2::Watchlists(database);

    for round in 0..25 {
        let lists_a = lists.clone();
        let lists_b = lists.clone();
        let lists_c = lists.clone();
        let (watched_result, skip_result, read_result) = tokio::join!(
            async move {
                lists_a
                    .set_watched(janus_v2::SetWatched {
                        item_id: 101,
                        is_watched: round % 2 == 0,
                        update_watchlist_recency: true,
                        expect_watchlist_id: Some(41),
                    })
                    .await
            },
            async move { lists_b.skip_watchlist(42).await },
            async move { lists_c.detail(41).await },
        );
        watched_result.expect("concurrent set_watched must not deadlock");
        skip_result.expect("concurrent skip_watchlist must not deadlock");
        read_result.expect("concurrent detail read must not deadlock").expect("watchlist 41 exists");
    }
}

#[tokio::test]
async fn order_mode_rejected_rank_write_rolls_back() {
    let rollback_database = seeded_memory_db().await;
    set_release_mode(&rollback_database, 41, true).await;
    install_reject_rank_trigger(&rollback_database).await;
    let rollback_lists = janus_v2::Watchlists(rollback_database.clone());
    let rollback_app = janus_v2::database_router(rollback_database);
    let before_rollback = rollback_lists.detail(41).await.unwrap().unwrap();

    let failed_switch = rollback_app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41")
                .header("content-type", "application/json")
                .body(Body::from(json!({"itemOrderMode":"custom"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(failed_switch.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(serde_json::from_str::<Value>(&body(failed_switch).await).unwrap()["code"], "internal_error");
    assert_eq!(rollback_lists.detail(41).await.unwrap().unwrap(), before_rollback);
}

#[tokio::test]
async fn mcp_create_update_and_order_mode_batches() {
    let database = seeded_memory_db().await;
    seed_release_tie_breaks(&database).await;
    let lists = janus_v2::Watchlists(database);
    let app = janus_v2::database_router(lists.0.clone());
    let session = mcp_session(&app, "watchlists-mcp-batches").await;

    let created = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"create_watchlists","arguments":{"watchlists":[
                {"name":"MCP created","description":"Created through MCP","itemOrderMode":"custom"},
                {"description":"Name is missing"},
                {"name":""}
            ]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let created_results = created["structuredContent"]["results"].as_array().unwrap();
    assert_eq!(created_results[0]["code"], "created");
    assert_eq!(created_results[1]["code"], "validation_error");
    assert_eq!(created_results[2]["message"], "Name is required");
    let created_id = created_results[0]["watchlist"]["id"].as_i64().unwrap();
    let created_detail = lists.detail(created_id).await.unwrap().unwrap();
    assert_eq!(
        created_detail.watchlist.watchlist.rotation_entry_position,
        created_detail.watchlist.watchlist.last_watched_at
    );

    let updated = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"update_watchlists","arguments":{"watchlists":[
                {"watchlistId":created_id,"description":null,"itemOrderMode":"release"},
                {"watchlistId":999999,"name":"Missing"},
                {"watchlistId":created_id}
            ]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let update_results = updated["structuredContent"]["results"].as_array().unwrap();
    assert_eq!(update_results[0]["code"], "updated");
    assert_eq!(update_results[1]["code"], "not_found");
    assert_eq!(update_results[2]["message"], "No fields to update.");
    assert_eq!(lists.detail(created_id).await.unwrap().unwrap().watchlist.watchlist.description, None);

    let reorder_release = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"reorder_watchlist_items","arguments":{"reorders":[{"watchlistId":41,"movedItemId":105,"referenceItemId":101,"position":"before"}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(reorder_release["structuredContent"]["results"][0]["code"], "not_custom_mode");

    let before_get = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let release_token = before_get["structuredContent"]["orderToken"].as_str().unwrap().to_owned();

    let _ = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"update_watchlists","arguments":{"watchlists":[{"watchlistId":41,"itemOrderMode":"custom"}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let after_custom = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_ne!(after_custom["structuredContent"]["orderToken"].as_str().unwrap(), release_token);

    let reorder_custom = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"reorder_watchlist_items","arguments":{"reorders":[{"watchlistId":41,"movedItemId":105,"referenceItemId":101,"position":"before"}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(reorder_custom["structuredContent"]["results"][0]["code"], "reordered");
    let custom_after_reorder = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(custom_after_reorder["structuredContent"]["watchlist"]["stats"]["nextUnwatched"]["id"], 105);

    let _ = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"update_watchlists","arguments":{"watchlists":[{"watchlistId":41,"itemOrderMode":"release"}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let restored = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(restored["structuredContent"]["orderToken"].as_str().unwrap(), release_token);

    let _ = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"update_watchlists","arguments":{"watchlists":[{"watchlistId":41,"itemOrderMode":"custom"}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let round_trip = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(round_trip.items[0].id, 105);
}

#[tokio::test]
async fn web_order_mode_release_and_custom_rendering() {
    let database = seeded_memory_db().await;
    seed_release_tie_breaks(&database).await;
    let app = janus_v2::database_router(database);

    let release_page = body(
        app.clone()
            .oneshot(
                Request::builder().uri("/watchlists/41?query=A%20Show&unwatched=true").body(Body::empty()).unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(release_page.contains("hx-select-oob=\"#watchlist-form\""));
    assert!(release_page.contains("<h2>2020</h2>") && !release_page.contains("<h2>2021</h2>"));
    assert!(release_page.contains("<span class=\"watched-run-range\">2020–2021</span>"));
    assert!(!release_page.contains("<watchlist-reorder"));

    let to_custom = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("name=Caf%C3%A9&itemOrderMode=custom"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(to_custom.status(), StatusCode::OK);

    let custom_page = body(
        app.clone()
            .oneshot(
                Request::builder().uri("/watchlists/41?query=A%20Show&unwatched=true").body(Body::empty()).unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(!custom_page.contains("<h2>2020</h2>") && custom_page.contains("<watchlist-reorder"));
    assert!(custom_page.contains("2 watched items"));
    assert!(custom_page.find("data-item-id=\"101\"").unwrap() < custom_page.find("data-item-id=\"104\"").unwrap());

    let reorder = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
                .header("content-type", "application/json")
                .body(Body::from(json!({"movedItemId":104,"referenceItemId":101,"position":"before"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&body(reorder).await).unwrap()["success"], true);

    let reordered_page = body(
        app.clone()
            .oneshot(
                Request::builder().uri("/watchlists/41?query=A%20Show&unwatched=false").body(Body::empty()).unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(
        reordered_page.find("data-item-id=\"104\"").unwrap() < reordered_page.find("data-item-id=\"101\"").unwrap()
    );
    assert!(!reordered_page.contains("<details class=\"watched-run\""));

    assert_eq!(switch_item_order_mode(&app, "release").await.status(), StatusCode::OK);
    let restored_release_page = body(
        app.oneshot(
            Request::builder().uri("/watchlists/41?query=A%20Show&unwatched=false").body(Body::empty()).unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(restored_release_page.contains("<h2>2020</h2>") && !restored_release_page.contains("<watchlist-reorder"));
    assert!(
        restored_release_page.find("data-item-id=\"101\"").unwrap()
            < restored_release_page.find("data-item-id=\"104\"").unwrap()
    );
}

#[tokio::test]
async fn web_and_mcp_order_mode_validation_errors() {
    let database = seeded_memory_db().await;
    seed_release_tie_breaks(&database).await;
    let app = janus_v2::database_router(database);
    let session = mcp_session(&app, "order-mode-invalid").await;

    let invalid_json = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41")
                .header("content-type", "application/json")
                .body(Body::from(json!({"itemOrderMode":"alphabetical"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(invalid_json.status(), StatusCode::BAD_REQUEST);
    assert_eq!(serde_json::from_str::<Value>(&body(invalid_json).await).unwrap()["message"], "Invalid order mode.");

    let invalid_htmx = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("name=Keep+Name&itemOrderMode=alphabetical"))
                .unwrap(),
        )
        .await
        .unwrap();
    let invalid_html = body(invalid_htmx).await;
    assert!(invalid_html.contains("Invalid order mode.") && !invalid_html.contains("aria-invalid=\"true\""));

    let blocked_reorder = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
                .header("content-type", "application/json")
                .body(Body::from(json!({"movedItemId":104,"referenceItemId":101,"position":"before"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&body(blocked_reorder).await).unwrap()["code"], "not_custom_mode");

    for invalid_mode in [json!("sideways"), Value::Null] {
        let malformed = result(
            rpc(
                &app,
                json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"update_watchlists","arguments":{"watchlists":[{"watchlistId":41,"itemOrderMode":invalid_mode}]}}}),
                Some(&session),
            )
            .await,
        )
        .await;
        assert_eq!(malformed["isError"], true, "{malformed}");
    }
}
