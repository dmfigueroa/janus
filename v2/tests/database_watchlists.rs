mod common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{Fixture, body, change_v1, mcp_session, result, rpc, schema_snapshot};
use serde_json::{Value, json};
use tower::ServiceExt;

#[tokio::test]
async fn web_create_preserves_validation_defaults_timestamps_and_v1_compatibility() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let schema = schema_snapshot(&database).await;
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database);

    let invalid = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists")
                .header("content-type", "application/json")
                .body(Body::from(json!({"name":"   "}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        serde_json::from_str::<Value>(&body(invalid).await).unwrap(),
        json!({"success":false,"code":"validation_error","message":"Name is required"})
    );

    let null_description = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"name":"From v2","description":null}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(null_description.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        serde_json::from_str::<Value>(&body(null_description).await).unwrap(),
        json!({"success":false,"code":"validation_error","message":"Invalid description."})
    );

    let created = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"name":"From v2","description":""}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);
    let created: Value = serde_json::from_str(&body(created).await).unwrap();
    assert_eq!(created["success"], true);
    assert_eq!(created["code"], "created");
    assert_eq!(created["message"], "Watchlist created.");
    assert_eq!(created["watchlist"]["name"], "From v2");
    assert_eq!(created["watchlist"]["description"], "");
    assert_eq!(created["watchlist"]["itemOrderMode"], "release");
    let id = created["watchlist"]["id"].as_i64().unwrap();

    let detail = lists.detail(id).await.unwrap().unwrap();
    let record = &detail.watchlist.watchlist;
    assert_eq!(record.created_at.len(), 19, "{}", record.created_at);
    assert_eq!(record.created_at[4..5], *"-");
    let created_updated_at = record.updated_at.as_deref().unwrap();
    assert_eq!(created_updated_at.len(), 19, "{created_updated_at}");
    assert!(record.paused_at.is_none());
    let rotation = record.last_watched_at.as_deref().unwrap();
    assert_eq!(rotation.len(), 23, "{rotation}");
    assert_eq!(record.item_order_mode, janus_v2::ItemOrderMode::Release);

    let htmx = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(
                    "name=HTMX+created&description=&itemOrderMode=custom",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(htmx.status(), StatusCode::NO_CONTENT);
    assert!(
        htmx.headers()["hx-trigger"]
            .to_str()
            .unwrap()
            .contains("watchlist-saved")
    );
    assert_eq!(body(htmx).await, "");

    let invalid_html = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("name=+&description=Kept&itemOrderMode=custom"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(invalid_html.status(), StatusCode::OK);
    let html = body(invalid_html).await;
    assert!(html.contains("Name is required"), "{html}");
    assert!(html.contains("Kept</textarea"), "{html}");
    assert!(!html.contains("<dialog"), "{html}");

    assert_eq!(schema, schema_snapshot(&lists.0).await);
    change_v1(&fixture, "check-web-created");
}

#[tokio::test]
async fn web_update_changes_only_submitted_fields_and_reports_stale_targets() {
    let fixture = Fixture::v1().await;
    let lists = janus_v2::Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let before = lists.detail(41).await.unwrap().unwrap().watchlist.watchlist;
    let app = janus_v2::database_router(lists.0.clone());

    let updated = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"name":"Renamed v2","description":"","itemOrderMode":"release"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(updated.status(), StatusCode::OK);
    assert_eq!(
        serde_json::from_str::<Value>(&body(updated).await).unwrap(),
        json!({"success":true,"code":"updated","message":"Watchlist updated.","watchlistId":41})
    );
    let after = lists.detail(41).await.unwrap().unwrap().watchlist.watchlist;
    assert_eq!(after.name, "Renamed v2");
    assert_eq!(after.description, None);
    assert_eq!(after.item_order_mode, janus_v2::ItemOrderMode::Release);
    assert_eq!(after.created_at, before.created_at);
    let updated_at = after.updated_at.as_deref().unwrap();
    assert_ne!(Some(updated_at), before.updated_at.as_deref());
    assert_eq!(updated_at.len(), 19, "{updated_at}");
    assert_eq!(after.last_watched_at, before.last_watched_at);
    assert_eq!(after.paused_at, before.paused_at);

    let missing = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/99999")
                .header("content-type", "application/json")
                .body(Body::from(json!({"name":"Missing"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        serde_json::from_str::<Value>(&body(missing).await).unwrap(),
        json!({"success":false,"code":"not_found","message":"Watchlist not found.","watchlistId":99999})
    );

    let empty = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(
                    "name=Renamed+v2&description=&itemOrderMode=custom",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(empty.status(), StatusCode::NO_CONTENT);
    assert!(
        empty.headers()["hx-trigger"]
            .to_str()
            .unwrap()
            .contains("Changes saved successfully")
    );

    let validation = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(
                    "name=&description=Still+here&itemOrderMode=custom",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(validation.status(), StatusCode::OK);
    let html = body(validation).await;
    assert!(html.contains("Name is required"), "{html}");
    assert!(html.contains("Still here"), "{html}");
    assert!(html.contains("id=\"watchlist-form\""), "{html}");
    assert!(
        html.contains("aria-describedby=\"watchlist-form-error\""),
        "{html}"
    );
}

#[tokio::test]
async fn switching_to_custom_order_initializes_release_ranks_and_round_trips() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-no-ranks");
    let lists = janus_v2::Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let app = janus_v2::database_router(lists.0.clone());
    let before = lists.detail(41).await.unwrap().unwrap();
    let release_ids = before.items.iter().map(|item| item.id).collect::<Vec<_>>();

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41")
                .header("content-type", "application/json")
                .body(Body::from(json!({"itemOrderMode":"custom"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let custom = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(
        custom.watchlist.watchlist.item_order_mode,
        janus_v2::ItemOrderMode::Custom
    );
    assert_eq!(
        custom.items.iter().map(|item| item.id).collect::<Vec<_>>(),
        release_ids
    );
    assert!(
        custom
            .items
            .iter()
            .enumerate()
            .all(|(index, item)| item.custom_rank == Some((index + 1) as i64))
    );

    let reordered = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41/reorder")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "movedItemId": release_ids[2],
                        "referenceItemId": release_ids[0],
                        "position": "before"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reordered.status(), StatusCode::OK);
    let manually_ordered = lists.detail(41).await.unwrap().unwrap();
    let manual_ids = manually_ordered
        .items
        .iter()
        .map(|item| item.id)
        .collect::<Vec<_>>();
    assert_eq!(
        manual_ids,
        vec![release_ids[2], release_ids[0], release_ids[1]]
    );
    let manual_ranks = manually_ordered
        .items
        .iter()
        .map(|item| item.custom_rank)
        .collect::<Vec<_>>();

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41")
                .header("content-type", "application/json")
                .body(Body::from(json!({"itemOrderMode":"release"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let release = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(
        release.watchlist.watchlist.item_order_mode,
        janus_v2::ItemOrderMode::Release
    );
    assert_eq!(
        release.items.iter().map(|item| item.id).collect::<Vec<_>>(),
        release_ids
    );

    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41")
                .header("content-type", "application/json")
                .body(Body::from(json!({"itemOrderMode":"custom"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let round_trip = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(
        round_trip
            .items
            .iter()
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        manual_ids
    );
    assert_eq!(
        round_trip
            .items
            .iter()
            .map(|item| item.custom_rank)
            .collect::<Vec<_>>(),
        manual_ranks
    );
}

#[tokio::test]
async fn mcp_create_and_update_keep_ordered_independent_batch_outcomes() {
    let fixture = Fixture::v1().await;
    let lists = janus_v2::Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let app = janus_v2::database_router(lists.0.clone());
    let initialized = rpc(
        &app,
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"WRITE_TEST_PLACEHOLDER","version":"1"}}}),
        None,
    )
    .await;
    let session = initialized.headers()["mcp-session-id"]
        .to_str()
        .unwrap()
        .to_owned();
    let _ = result(initialized).await;
    let tools = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            Some(&session),
        )
        .await,
    )
    .await;
    let tools = tools["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 10);
    let create = tools
        .iter()
        .find(|tool| tool["name"] == "create_watchlists")
        .unwrap();
    assert_eq!(create["annotations"]["readOnlyHint"], false);
    assert_eq!(create["annotations"]["destructiveHint"], false);
    assert_eq!(
        create["inputSchema"]["properties"]["watchlists"]["minItems"],
        1
    );
    assert_eq!(
        create["outputSchema"]["properties"]["results"]["items"]["required"],
        json!(["index", "success", "code", "message"])
    );
    let update = tools
        .iter()
        .find(|tool| tool["name"] == "update_watchlists")
        .unwrap();
    assert_eq!(update["annotations"]["readOnlyHint"], false);
    assert_eq!(update["annotations"]["destructiveHint"], false);

    let created = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"create_watchlists","arguments":{"watchlists":[
                {"name":"MCP created","description":"Created through MCP","itemOrderMode":"custom"},
                {"description":"Name is missing"},
                {"name":""}
            ]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let results = created["structuredContent"]["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0]["index"], 0);
    assert_eq!(results[0]["success"], true);
    assert_eq!(results[0]["code"], "created");
    assert_eq!(results[0]["message"], "Watchlist created.");
    assert_eq!(results[0]["watchlist"]["name"], "MCP created");
    assert_eq!(
        results[0]["watchlist"]["description"],
        "Created through MCP"
    );
    assert_eq!(results[0]["watchlist"]["itemOrderMode"], "custom");
    assert_eq!(results[1]["index"], 1);
    assert_eq!(results[1]["success"], false);
    assert_eq!(results[1]["code"], "validation_error");
    assert_eq!(results[1]["message"], "Name is required");
    assert_eq!(results[2]["message"], "Name is required");
    let created_id = results[0]["watchlist"]["id"].as_i64().unwrap();

    let updated = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"update_watchlists","arguments":{"watchlists":[
                {"watchlistId":created_id,"description":null,"itemOrderMode":"release"},
                {"watchlistId":999999,"name":"Missing"},
                {"watchlistId":created_id}
            ]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let results = updated["structuredContent"]["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0]["index"], 0);
    assert_eq!(results[0]["success"], true);
    assert_eq!(results[0]["code"], "updated");
    assert_eq!(results[0]["message"], "Watchlist updated.");
    assert_eq!(results[0]["watchlistId"], created_id);
    assert_eq!(results[1]["index"], 1);
    assert_eq!(results[1]["success"], false);
    assert_eq!(results[1]["code"], "not_found");
    assert_eq!(results[1]["message"], "Watchlist not found.");
    assert_eq!(results[1]["watchlistId"], 999999);
    assert_eq!(results[2]["success"], false);
    assert_eq!(results[2]["code"], "validation_error");
    assert_eq!(results[2]["message"], "No fields to update.");
    assert_eq!(results[2]["watchlistId"], created_id);

    let detail = lists.detail(created_id).await.unwrap().unwrap();
    assert_eq!(detail.watchlist.watchlist.description, None);
    assert_eq!(
        detail.watchlist.watchlist.item_order_mode,
        janus_v2::ItemOrderMode::Release
    );
    assert!(detail.watchlist.watchlist.updated_at.is_some());
    change_v1(&fixture, "check-mcp-created");
}

#[tokio::test]
async fn mcp_update_watchlists_preserves_custom_ranks_across_order_modes() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release");
    let lists = janus_v2::Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let release_items = lists
        .detail(41)
        .await
        .unwrap()
        .unwrap()
        .items
        .iter()
        .map(|item| (item.id, item.custom_rank))
        .collect::<Vec<_>>();
    assert_eq!(
        release_items,
        vec![(101, Some(2)), (102, Some(1)), (103, None)]
    );
    let app = janus_v2::database_router(lists.0.clone());
    let initialized = rpc(
        &app,
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"order-mode-test","version":"1"}}}),
        None,
    )
    .await;
    let session = initialized.headers()["mcp-session-id"]
        .to_str()
        .unwrap()
        .to_owned();
    let _ = result(initialized).await;

    let response = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"update_watchlists","arguments":{"watchlists":[{"watchlistId":41,"itemOrderMode":"custom"}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(response["structuredContent"]["results"][0]["success"], true);

    let custom = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(
        custom
            .items
            .iter()
            .map(|item| (item.id, item.custom_rank))
            .collect::<Vec<_>>(),
        vec![(102, Some(1)), (101, Some(2)), (103, None)]
    );

    let response = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"update_watchlists","arguments":{"watchlists":[{"watchlistId":41,"itemOrderMode":"release"}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(response["structuredContent"]["results"][0]["success"], true);
    let response = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"update_watchlists","arguments":{"watchlists":[{"watchlistId":41,"itemOrderMode":"custom"}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(response["structuredContent"]["results"][0]["success"], true);
    let round_trip = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(
        round_trip
            .items
            .iter()
            .map(|item| (item.id, item.custom_rank))
            .collect::<Vec<_>>(),
        vec![(102, Some(1)), (101, Some(2)), (103, None)]
    );
}

#[tokio::test]
async fn order_mode_transitions_preserve_tie_breaks_mixed_ranks_rollback_and_v1_reads() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let schema_before = schema_snapshot(&database).await;
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database.clone());

    let initial = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(
        initial.watchlist.watchlist.item_order_mode,
        janus_v2::ItemOrderMode::Release
    );
    assert_eq!(
        initial.items.iter().map(|item| item.id).collect::<Vec<_>>(),
        vec![101, 104, 102, 106, 103, 105]
    );

    let to_custom = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41")
                .header("content-type", "application/json")
                .body(Body::from(json!({"itemOrderMode":"custom"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(to_custom.status(), StatusCode::OK);

    let custom = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(
        custom
            .items
            .iter()
            .map(|item| (item.id, item.custom_rank))
            .collect::<Vec<_>>(),
        vec![
            (101, Some(1)),
            (104, Some(2)),
            (102, Some(3)),
            (106, Some(4)),
            (103, Some(5)),
            (105, Some(6)),
        ]
    );

    let reorder = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41/reorder")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"movedItemId":105,"referenceItemId":101,"position":"before"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reorder.status(), StatusCode::OK);

    let to_release = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41")
                .header("content-type", "application/json")
                .body(Body::from(json!({"itemOrderMode":"release"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(to_release.status(), StatusCode::OK);

    change_v1(&fixture, "add-unranked-in-release");
    let release_with_new = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(
        release_with_new
            .items
            .iter()
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        vec![107, 101, 104, 102, 106, 103, 105]
    );

    let back_to_custom = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41")
                .header("content-type", "application/json")
                .body(Body::from(json!({"itemOrderMode":"custom"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(back_to_custom.status(), StatusCode::OK);

    let mixed_custom = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(
        mixed_custom
            .items
            .iter()
            .map(|item| (item.id, item.custom_rank))
            .collect::<Vec<_>>(),
        vec![
            (105, Some(1)),
            (101, Some(2)),
            (104, Some(3)),
            (102, Some(4)),
            (106, Some(5)),
            (103, Some(6)),
            (107, None),
        ]
    );
    assert_eq!(schema_before, schema_snapshot(&database).await);
    change_v1(&fixture, "check-order-mode-v1-read");

    let rollback_fixture = Fixture::v1().await;
    change_v1(&rollback_fixture, "release-no-ranks");
    change_v1(&rollback_fixture, "reject-rank");
    let rollback_database = janus_v2::open_database(&rollback_fixture.0).await.unwrap();
    let rollback_lists = janus_v2::Watchlists(rollback_database.clone());
    let rollback_app = janus_v2::database_router(rollback_database);
    let before_rollback = rollback_lists.detail(41).await.unwrap().unwrap();

    let failed_switch = rollback_app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41")
                .header("content-type", "application/json")
                .body(Body::from(json!({"itemOrderMode":"custom"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(failed_switch.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        serde_json::from_str::<Value>(&body(failed_switch).await).unwrap()["code"],
        "internal_error"
    );
    assert_eq!(
        rollback_lists.detail(41).await.unwrap().unwrap(),
        before_rollback
    );
}

#[tokio::test]
async fn web_order_mode_changes_reconcile_filters_grouping_reorder_and_validation() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);

    let invalid_json = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"itemOrderMode":"alphabetical"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(invalid_json.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        serde_json::from_str::<Value>(&body(invalid_json).await).unwrap(),
        json!({
            "success": false,
            "code": "validation_error",
            "message": "Invalid order mode.",
            "watchlistId": 41
        })
    );

    let invalid_htmx = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("name=Keep+Name&itemOrderMode=alphabetical"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(invalid_htmx.status(), StatusCode::OK);
    let invalid_html = body(invalid_htmx).await;
    assert!(
        invalid_html.contains("Invalid order mode."),
        "{invalid_html}"
    );
    assert!(
        !invalid_html.contains("aria-invalid=\"true\""),
        "{invalid_html}"
    );

    let release_page = body(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/v2/watchlists/41?query=A%20Show&unwatched=true")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(release_page.contains("hx-select-oob=\"#watchlist-form\""));
    assert!(release_page.contains("value=\"A Show\""));
    assert!(release_page.contains("<h2>2020</h2>"));
    assert!(release_page.contains("<h2>2021</h2>"));
    assert_eq!(
        release_page
            .matches("<details class=\"watched-run\">")
            .count(),
        2
    );
    assert!(release_page.contains("<div class=\"timeline\">"));
    assert!(!release_page.contains("<watchlist-reorder"));
    assert!(!release_page.contains("reorder-handle"));

    let blocked_reorder = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41/reorder")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"movedItemId":104,"referenceItemId":101,"position":"before"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&body(blocked_reorder).await).unwrap()["code"],
        "not_custom_mode"
    );

    let to_custom = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("name=Caf%C3%A9&itemOrderMode=custom"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(to_custom.status(), StatusCode::NO_CONTENT);

    let custom_page = body(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/v2/watchlists/41?query=A%20Show&unwatched=true")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(custom_page.contains("value=\"A Show\""));
    assert!(!custom_page.contains("<h2>2020</h2>"));
    assert!(!custom_page.contains("<h2>2021</h2>"));
    assert_eq!(
        custom_page
            .matches("<details class=\"watched-run\">")
            .count(),
        1
    );
    assert!(custom_page.contains("2 watched items"));
    assert!(custom_page.contains("<watchlist-reorder"));
    assert!(custom_page.contains("reorder-handle"));
    assert!(custom_page.contains("value=\"custom\""));
    assert!(
        custom_page.find("data-item-id=\"101\"").unwrap()
            < custom_page.find("data-item-id=\"104\"").unwrap()
    );

    let reorder = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41/reorder")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"movedItemId":104,"referenceItemId":101,"position":"before"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&body(reorder).await).unwrap()["success"],
        true
    );

    let reordered_page = body(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/v2/watchlists/41?query=A%20Show&unwatched=false")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(
        reordered_page.find("data-item-id=\"104\"").unwrap()
            < reordered_page.find("data-item-id=\"101\"").unwrap()
    );
    assert!(!reordered_page.contains("<details class=\"watched-run\">"));

    let back_to_release = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/41")
                .header("content-type", "application/json")
                .body(Body::from(json!({"itemOrderMode":"release"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(back_to_release.status(), StatusCode::OK);

    let restored_release_page = body(
        app.oneshot(
            Request::builder()
                .uri("/v2/watchlists/41?query=A%20Show&unwatched=false")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(restored_release_page.contains("<h2>2020</h2>"));
    assert!(restored_release_page.contains("<div class=\"timeline\">"));
    assert!(!restored_release_page.contains("<watchlist-reorder"));
    assert!(
        restored_release_page.find("data-item-id=\"101\"").unwrap()
            < restored_release_page.find("data-item-id=\"104\"").unwrap()
    );
}

#[tokio::test]
async fn mcp_order_mode_contracts_validate_inputs_preserve_batches_and_sync_reads() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);
    let initialized = rpc(
        &app,
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"order-mode-contract","version":"1"}}}),
        None,
    )
    .await;
    let session = initialized.headers()["mcp-session-id"]
        .to_str()
        .unwrap()
        .to_owned();
    let _ = result(initialized).await;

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

    let before_get = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let release_token = before_get["structuredContent"]["orderToken"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        before_get["structuredContent"]["watchlist"]["itemOrderMode"],
        "release"
    );

    let batch = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"update_watchlists","arguments":{"watchlists":[
                {"watchlistId":41,"itemOrderMode":"custom"},
                {"watchlistId":999999,"itemOrderMode":"custom"},
                {"watchlistId":41}
            ]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let results = batch["structuredContent"]["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0]["code"], "updated");
    assert_eq!(results[1]["code"], "not_found");
    assert_eq!(results[1]["watchlistId"], 999999);
    assert_eq!(results[2]["code"], "validation_error");
    assert_eq!(results[2]["message"], "No fields to update.");

    let after_custom_get = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(
        after_custom_get["structuredContent"]["watchlist"]["itemOrderMode"],
        "custom"
    );
    assert_ne!(
        after_custom_get["structuredContent"]["orderToken"]
            .as_str()
            .unwrap(),
        release_token
    );

    let reorder_in_custom = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"reorder_watchlist_items","arguments":{"reorders":[{"watchlistId":41,"movedItemId":105,"referenceItemId":101,"position":"before"}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(
        reorder_in_custom["structuredContent"]["results"][0]["code"],
        "reordered"
    );

    let custom_after_reorder = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(
        custom_after_reorder["structuredContent"]["watchlist"]["stats"]["nextUnwatched"]["id"],
        105
    );

    let switch_release = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"update_watchlists","arguments":{"watchlists":[{"watchlistId":41,"itemOrderMode":"release"}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(
        switch_release["structuredContent"]["results"][0]["code"],
        "updated"
    );

    let after_release_get = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(
        after_release_get["structuredContent"]["watchlist"]["stats"]["nextUnwatched"]["id"],
        101
    );
    assert_eq!(
        after_release_get["structuredContent"]["orderToken"]
            .as_str()
            .unwrap(),
        release_token
    );

    let reorder_in_release = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"reorder_watchlist_items","arguments":{"reorders":[{"watchlistId":41,"movedItemId":105,"referenceItemId":101,"position":"before"}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(
        reorder_in_release["structuredContent"]["results"][0]["code"],
        "not_custom_mode"
    );
}
