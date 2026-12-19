use crate::common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{Fixture, body, change_v1, mcp_session, result, rpc, schema_snapshot};
use serde_json::{Value, json};
use tower::ServiceExt;

#[tokio::test]
async fn web_create_missing_name_is_validation_error() {
    let fixture = Fixture::v1().await;
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());

    let invalid = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists")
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
}

#[tokio::test]
async fn web_create_null_description_is_validation_error() {
    let fixture = Fixture::v1().await;
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());

    let null_description = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists")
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
}

#[tokio::test]
async fn web_create_json_stores_release_defaults_and_timestamps() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let schema = schema_snapshot(&database).await;
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database);

    let created = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists")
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
    assert_eq!(record.rotation_entry_position.as_deref(), Some(rotation));
    assert_eq!(record.item_order_mode, janus_v2::ItemOrderMode::Release);
    assert_eq!(schema, schema_snapshot(&lists.0).await);
}

#[tokio::test]
async fn web_create_htmx_is_no_content() {
    let fixture = Fixture::v1().await;
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());

    let htmx = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(
                    "name=HTMX+created&description=&itemOrderMode=custom",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(htmx.status(), StatusCode::OK);
    assert_eq!(htmx.headers()["hx-reswap"], "none");
    assert!(
        htmx.headers()["hx-trigger"]
            .to_str()
            .unwrap()
            .contains("watchlist-saved")
    );
    let notice = body(htmx).await;
    assert!(notice.contains("Watchlist created successfully"));
    assert!(notice.contains("hx-swap-oob=\"outerHTML\""));
}

#[tokio::test]
async fn web_create_htmx_validation_keeps_description() {
    let fixture = Fixture::v1().await;
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());

    let invalid_html = app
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
    assert_eq!(invalid_html.status(), StatusCode::OK);
    let html = body(invalid_html).await;
    assert!(html.contains("Name is required"), "{html}");
    assert!(html.contains("Kept</textarea"), "{html}");
    assert!(!html.contains("<dialog"), "{html}");
}

#[tokio::test]
async fn web_create_v1_reads_created_lists() {
    let fixture = Fixture::v1().await;
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());

    let created = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"name":"From v2","description":""}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);

    let htmx = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(
                    "name=HTMX+created&description=&itemOrderMode=custom",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(htmx.status(), StatusCode::OK);

    change_v1(&fixture, "check-web-created");
}

#[tokio::test]
async fn web_update_partial_changes_only_submitted_fields() {
    let fixture = Fixture::v1().await;
    let lists = janus_v2::Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let before = lists.detail(41).await.unwrap().unwrap().watchlist.watchlist;
    let app = janus_v2::database_router(lists.0.clone());

    let updated = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41")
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
}

#[tokio::test]
async fn web_update_missing_watchlist_is_not_found() {
    let fixture = Fixture::v1().await;
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());

    let missing = app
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
    assert_eq!(
        serde_json::from_str::<Value>(&body(missing).await).unwrap(),
        json!({"success":false,"code":"not_found","message":"Watchlist not found.","watchlistId":99999})
    );
}

#[tokio::test]
async fn web_update_htmx_empty_body_is_no_content() {
    let fixture = Fixture::v1().await;
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());

    // Match prior renamed state so the form submit is a no-op save.
    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"name":"Renamed v2","description":"","itemOrderMode":"custom"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    let empty = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(
                    "name=Renamed+v2&description=&itemOrderMode=custom",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(empty.status(), StatusCode::OK);
    assert_eq!(empty.headers()["hx-reswap"], "none");
    assert!(
        empty.headers()["hx-trigger"]
            .to_str()
            .unwrap()
            .contains("Changes saved successfully")
    );
    assert!(body(empty).await.contains("Changes saved successfully"));
}

#[tokio::test]
async fn web_update_htmx_validation_page() {
    let fixture = Fixture::v1().await;
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());

    let validation = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41")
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
async fn switching_to_custom_order_initializes_release_ranks() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-no-ranks");
    let lists = janus_v2::Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let app = janus_v2::database_router(lists.0.clone());
    let before = lists.detail(41).await.unwrap().unwrap();
    let release_ids = before.items.iter().map(|item| item.id).collect::<Vec<_>>();

    let response = switch_item_order_mode(&app, "custom").await;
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
}

#[tokio::test]
async fn switching_to_custom_order_allows_manual_reorder() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-no-ranks");
    let lists = janus_v2::Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let app = janus_v2::database_router(lists.0.clone());
    let release_ids = lists
        .detail(41)
        .await
        .unwrap()
        .unwrap()
        .items
        .iter()
        .map(|item| item.id)
        .collect::<Vec<_>>();
    assert_eq!(
        switch_item_order_mode(&app, "custom").await.status(),
        StatusCode::OK
    );

    let reordered = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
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
    assert_eq!(
        manually_ordered
            .items
            .iter()
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        vec![release_ids[2], release_ids[0], release_ids[1]]
    );
}

#[tokio::test]
async fn switching_back_to_release_restores_release_ids() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-no-ranks");
    let lists = janus_v2::Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let app = janus_v2::database_router(lists.0.clone());
    let release_ids = lists
        .detail(41)
        .await
        .unwrap()
        .unwrap()
        .items
        .iter()
        .map(|item| item.id)
        .collect::<Vec<_>>();
    assert_eq!(
        switch_item_order_mode(&app, "custom").await.status(),
        StatusCode::OK
    );
    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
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

    let response = switch_item_order_mode(&app, "release").await;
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
}

#[tokio::test]
async fn switching_to_custom_again_restores_manual_ranks() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-no-ranks");
    let lists = janus_v2::Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let app = janus_v2::database_router(lists.0.clone());
    let release_ids = lists
        .detail(41)
        .await
        .unwrap()
        .unwrap()
        .items
        .iter()
        .map(|item| item.id)
        .collect::<Vec<_>>();
    assert_eq!(
        switch_item_order_mode(&app, "custom").await.status(),
        StatusCode::OK
    );
    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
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
    let manually_ordered = lists.detail(41).await.unwrap().unwrap();
    let manual_ids = manually_ordered
        .items
        .iter()
        .map(|item| item.id)
        .collect::<Vec<_>>();
    let manual_ranks = manually_ordered
        .items
        .iter()
        .map(|item| item.custom_rank)
        .collect::<Vec<_>>();
    assert_eq!(
        switch_item_order_mode(&app, "release").await.status(),
        StatusCode::OK
    );

    let response = switch_item_order_mode(&app, "custom").await;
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
async fn mcp_create_and_update_tool_annotations() {
    let fixture = Fixture::v1().await;
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());
    let session = mcp_session(&app, "write-annotations").await;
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
}

#[tokio::test]
async fn mcp_create_watchlists_ordered_batch_outcomes() {
    let fixture = Fixture::v1().await;
    let lists = janus_v2::Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let app = janus_v2::database_router(lists.0.clone());
    let session = mcp_session(&app, "create-batch").await;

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
    let detail = lists.detail(created_id).await.unwrap().unwrap();
    assert_eq!(
        detail.watchlist.watchlist.description.as_deref(),
        Some("Created through MCP")
    );
    assert_eq!(
        detail.watchlist.watchlist.item_order_mode,
        janus_v2::ItemOrderMode::Custom
    );
    assert!(detail.watchlist.watchlist.last_watched_at.is_some());
    assert_eq!(
        detail.watchlist.watchlist.rotation_entry_position,
        detail.watchlist.watchlist.last_watched_at
    );
}

#[tokio::test]
async fn mcp_update_watchlists_ordered_batch_outcomes() {
    let fixture = Fixture::v1().await;
    let lists = janus_v2::Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let app = janus_v2::database_router(lists.0.clone());
    let session = mcp_session(&app, "update-batch").await;

    let created = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"create_watchlists","arguments":{"watchlists":[
                {"name":"MCP created","description":"Created through MCP","itemOrderMode":"custom"}
            ]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let created_id = created["structuredContent"]["results"][0]["watchlist"]["id"]
        .as_i64()
        .unwrap();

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
async fn mcp_update_watchlists_switch_to_custom_preserves_release_ranks() {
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
    let session = mcp_session(&app, "order-mode-to-custom").await;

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
        vec![(102, Some(1)), (101, Some(2)), (103, Some(3))]
    );
}

#[tokio::test]
async fn mcp_update_watchlists_custom_ranks_survive_release_round_trip() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release");
    let lists = janus_v2::Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let app = janus_v2::database_router(lists.0.clone());
    let session = mcp_session(&app, "order-mode-round-trip").await;

    for (id, mode) in [(2, "custom"), (3, "release"), (4, "custom")] {
        let response = result(
            rpc(
                &app,
                json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"update_watchlists","arguments":{"watchlists":[{"watchlistId":41,"itemOrderMode":mode}]}}}),
                Some(&session),
            )
            .await,
        )
        .await;
        assert_eq!(response["structuredContent"]["results"][0]["success"], true);
    }
    let round_trip = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(
        round_trip
            .items
            .iter()
            .map(|item| (item.id, item.custom_rank))
            .collect::<Vec<_>>(),
        vec![(102, Some(1)), (101, Some(2)), (103, Some(3))]
    );
}

#[tokio::test]
async fn order_mode_switch_to_custom_assigns_release_ranks() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let lists = janus_v2::Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let app = janus_v2::database_router(lists.0.clone());

    let initial = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(
        initial.watchlist.watchlist.item_order_mode,
        janus_v2::ItemOrderMode::Release
    );
    assert_eq!(
        initial.items.iter().map(|item| item.id).collect::<Vec<_>>(),
        vec![101, 104, 102, 106, 103, 105]
    );

    assert_eq!(
        switch_item_order_mode(&app, "custom").await.status(),
        StatusCode::OK
    );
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
}

#[tokio::test]
async fn order_mode_reorder_in_custom() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let lists = janus_v2::Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let app = janus_v2::database_router(lists.0.clone());
    assert_eq!(
        switch_item_order_mode(&app, "custom").await.status(),
        StatusCode::OK
    );

    let reorder = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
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
    let after = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(after.items[0].id, 105);
    assert_eq!(after.items[1].id, 101);
}

#[tokio::test]
async fn order_mode_switch_to_release() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let lists = janus_v2::Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let app = janus_v2::database_router(lists.0.clone());
    assert_eq!(
        switch_item_order_mode(&app, "custom").await.status(),
        StatusCode::OK
    );
    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"movedItemId":105,"referenceItemId":101,"position":"before"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    let to_release = switch_item_order_mode(&app, "release").await;
    assert_eq!(to_release.status(), StatusCode::OK);
    let release = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(
        release.watchlist.watchlist.item_order_mode,
        janus_v2::ItemOrderMode::Release
    );
    assert_eq!(
        release.items.iter().map(|item| item.id).collect::<Vec<_>>(),
        vec![101, 104, 102, 106, 103, 105]
    );
}

#[tokio::test]
async fn order_mode_v1_insert_sorts_into_release_order() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let lists = janus_v2::Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let app = janus_v2::database_router(lists.0.clone());
    assert_eq!(
        switch_item_order_mode(&app, "custom").await.status(),
        StatusCode::OK
    );
    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"movedItemId":105,"referenceItemId":101,"position":"before"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        switch_item_order_mode(&app, "release").await.status(),
        StatusCode::OK
    );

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
}

#[tokio::test]
async fn order_mode_switch_back_to_custom_applies_tie_break() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let schema_before = schema_snapshot(&database).await;
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database.clone());
    assert_eq!(
        switch_item_order_mode(&app, "custom").await.status(),
        StatusCode::OK
    );
    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"movedItemId":105,"referenceItemId":101,"position":"before"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        switch_item_order_mode(&app, "release").await.status(),
        StatusCode::OK
    );
    change_v1(&fixture, "add-unranked-in-release");

    let back_to_custom = switch_item_order_mode(&app, "custom").await;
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
            (107, Some(7)),
        ]
    );
    assert_eq!(schema_before, schema_snapshot(&database).await);
    change_v1(&fixture, "check-order-mode-v1-read");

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
    let anchored_item = after_anchor
        .items
        .iter()
        .find(|item| item.tmdb_id == "anchored-before-107")
        .expect("anchored item inserted");
    assert_eq!(anchored_item.custom_rank, Some(7));
    assert_eq!(
        after_anchor
            .items
            .iter()
            .find(|item| item.id == 107)
            .expect("backfilled item still present")
            .custom_rank,
        Some(8)
    );
}

#[tokio::test]
async fn open_database_handles_concurrent_reads_and_writes_without_shared_cache_deadlock() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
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
        read_result
            .expect("concurrent detail read must not deadlock")
            .expect("watchlist 41 exists");
    }
}

#[tokio::test]
async fn order_mode_rejected_rank_write_rolls_back() {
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
                .uri("/watchlists/41")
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
async fn web_order_mode_invalid_json_is_validation_error() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());

    let invalid_json = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41")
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
}

#[tokio::test]
async fn web_order_mode_invalid_htmx_rerenders_form() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());

    let invalid_htmx = app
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
}

#[tokio::test]
async fn web_order_mode_release_page_groups_by_year_without_reorder() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());

    let release_page = body(
        app.oneshot(
            Request::builder()
                .uri("/watchlists/41?query=A%20Show&unwatched=true")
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
            .matches("<details class=\"watched-run\"")
            .count(),
        2
    );
    assert!(release_page.contains("<div class=\"timeline\""));
    assert!(!release_page.contains("<watchlist-reorder"));
    assert!(!release_page.contains("reorder-handle"));
}

#[tokio::test]
async fn web_order_mode_reorder_in_release_is_rejected() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());

    let blocked_reorder = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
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
}

#[tokio::test]
async fn web_order_mode_custom_page_has_reorder_and_watched_run() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());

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
        app.oneshot(
            Request::builder()
                .uri("/watchlists/41?query=A%20Show&unwatched=true")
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
            .matches("<details class=\"watched-run\"")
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
}

#[tokio::test]
async fn web_order_mode_custom_reorder_drops_watched_run_group() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());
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

    let reorder = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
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
        app.oneshot(
            Request::builder()
                .uri("/watchlists/41?query=A%20Show&unwatched=false")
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
    assert!(!reordered_page.contains("<details class=\"watched-run\""));
}

#[tokio::test]
async fn web_order_mode_switch_back_to_release_restores_year_groups() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());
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
    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"movedItemId":104,"referenceItemId":101,"position":"before"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    let back_to_release = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41")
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
                .uri("/watchlists/41?query=A%20Show&unwatched=false")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(restored_release_page.contains("<h2>2020</h2>"));
    assert!(restored_release_page.contains("<div class=\"timeline\""));
    assert!(!restored_release_page.contains("<watchlist-reorder"));
    assert!(
        restored_release_page.find("data-item-id=\"101\"").unwrap()
            < restored_release_page.find("data-item-id=\"104\"").unwrap()
    );
}

#[tokio::test]
async fn mcp_order_mode_invalid_mode_is_json_rpc_error() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());
    let session = mcp_session(&app, "order-mode-invalid").await;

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

#[tokio::test]
async fn mcp_order_mode_batch_updated_not_found_validation() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());
    let session = mcp_session(&app, "order-mode-batch").await;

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
}

#[tokio::test]
async fn mcp_get_watchlist_after_custom_batch_shows_new_order_token() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());
    let session = mcp_session(&app, "order-mode-token").await;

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

    let _ = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"update_watchlists","arguments":{"watchlists":[
                {"watchlistId":41,"itemOrderMode":"custom"}
            ]}}}),
            Some(&session),
        )
        .await,
    )
    .await;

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
}

#[tokio::test]
async fn mcp_order_mode_reorder_in_custom_updates_next_unwatched() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());
    let session = mcp_session(&app, "order-mode-reorder").await;
    let _ = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"update_watchlists","arguments":{"watchlists":[{"watchlistId":41,"itemOrderMode":"custom"}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;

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
}

#[tokio::test]
async fn mcp_order_mode_switch_back_to_release_restores_token() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());
    let session = mcp_session(&app, "order-mode-release").await;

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
    let _ = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"update_watchlists","arguments":{"watchlists":[{"watchlistId":41,"itemOrderMode":"custom"}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let _ = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"reorder_watchlist_items","arguments":{"reorders":[{"watchlistId":41,"movedItemId":105,"referenceItemId":101,"position":"before"}]}}}),
            Some(&session),
        )
        .await,
    )
    .await;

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
}

#[tokio::test]
async fn mcp_order_mode_reorder_in_release_is_not_custom_mode() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release-tie-breaks");
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());
    let session = mcp_session(&app, "order-mode-release-reorder").await;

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
