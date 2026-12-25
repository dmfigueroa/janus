use crate::common;

use common::{mcp_session, result, rpc, seeded_memory_db};
use janus_v2::{LifecycleOutcome, Watchlists};
use serde_json::{Value, json};

struct Client {
    lists: Watchlists,
    app: axum::Router,
    session: String,
}

impl Client {
    async fn open(name: &str) -> Self {
        let lists = Watchlists(seeded_memory_db().await);
        let app = janus_v2::database_router(lists.0.clone());
        let session = mcp_session(&app, name).await;
        Self { lists, app, session }
    }

    async fn call(&self, tool: &str, arguments: Value) -> Value {
        result(
            rpc(
                &self.app,
                json!({
                    "jsonrpc": "2.0",
                    "id": 2,
                    "method": "tools/call",
                    "params": {"name": tool, "arguments": arguments}
                }),
                Some(&self.session),
            )
            .await,
        )
        .await
    }
}

fn arguments(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap()
}

fn assert_tool_error(response: &Value, message: &str) {
    assert_eq!(response["isError"], true, "{response}");
    assert_eq!(response["content"][0]["text"], message, "{response}");
    assert!(response.get("structuredContent").is_none() || response["structuredContent"].is_null(), "{response}");
}

fn assert_results(response: &Value, rows: Value) {
    assert_ne!(response.get("isError"), Some(&json!(true)), "{response}");
    assert_eq!(response["structuredContent"]["results"], rows, "{response}");
}

fn validation(message: &str) -> Value {
    json!({"index": 0, "success": false, "code": "validation_error", "message": message})
}

#[tokio::test]
async fn batch_tools_reject_malformed_envelopes_and_field_types() {
    let client = Client::open("batch-envelope-errors").await;
    for (tool, args, message) in [
        ("create_watchlists", json!({}), "watchlists must be a non-empty array"),
        ("update_watchlists", json!({"watchlists": []}), "watchlists must be a non-empty array"),
        ("reorder_watchlist_items", json!({"reorders": {}}), "reorders must be a non-empty array"),
        ("edit_watchlist_items", json!({"edits": []}), "edits must be a non-empty array"),
        ("set_watchlist_items_watched", json!({"updates": null}), "updates must be a non-empty array"),
        ("skip_watchlists", json!({"watchlistIds": []}), "watchlistIds must be a non-empty array"),
        ("create_watchlists", json!({"watchlists": [{"name": null}]}), "Invalid watchlist input"),
        (
            "create_watchlists",
            json!({"watchlists": [{"name": "Named", "description": null}]}),
            "Invalid watchlist input",
        ),
        (
            "create_watchlists",
            json!({"watchlists": [{"name": "Named", "itemOrderMode": "weekly"}]}),
            "Invalid watchlist input",
        ),
        (
            "update_watchlists",
            json!({"watchlists": [{"watchlistId": "41", "name": "Renamed"}]}),
            "Invalid watchlist input",
        ),
        ("update_watchlists", json!({"watchlists": [{"watchlistId": 41, "name": null}]}), "Invalid watchlist input"),
        (
            "update_watchlists",
            json!({"watchlists": [{"watchlistId": 41, "description": 1}]}),
            "Invalid watchlist input",
        ),
        (
            "update_watchlists",
            json!({"watchlists": [{"watchlistId": 41, "itemOrderMode": "sideways"}]}),
            "Invalid watchlist input",
        ),
        (
            "reorder_watchlist_items",
            arguments(
                r#"{"reorders":[{"watchlistId":1.0,"movedItemId":101,"referenceItemId":102,"position":"before"}]}"#,
            ),
            "Invalid reorder input",
        ),
        (
            "reorder_watchlist_items",
            arguments(
                r#"{"reorders":[{"watchlistId":9223372036854775808,"movedItemId":101,"referenceItemId":102,"position":"before"}]}"#,
            ),
            "Invalid reorder input",
        ),
        (
            "reorder_watchlist_items",
            json!({"reorders": [{"watchlistId": 41, "movedItemId": 101, "referenceItemId": 102, "position": "Before"}]}),
            "Invalid reorder input",
        ),
        (
            "edit_watchlist_items",
            json!({"edits": [{"watchlistId": 41, "watchlistItemId": 101, "title": null}]}),
            "Invalid watchlist item edit input",
        ),
        (
            "set_watchlist_items_watched",
            json!({"updates": [{"watchlistItemId": 101, "isWatched": "yes"}]}),
            "Invalid watchlist item watched input",
        ),
    ] {
        assert_tool_error(&client.call(tool, args).await, message);
    }
}

#[tokio::test]
async fn batch_tools_report_entry_level_validation_and_echo_valid_ids() {
    let client = Client::open("batch-entry-validation").await;
    for (tool, args, expected) in [
        (
            "create_watchlists",
            json!({"watchlists": [{"name": "   ", "extra": true}], "ignored": true}),
            json!([validation("Name is required")]),
        ),
        ("update_watchlists", json!({"watchlists": [{"description": null}]}), json!([validation("Required")])),
        (
            "update_watchlists",
            arguments(r#"{"watchlists":[{"watchlistId":1.0,"name":"Nope"}]}"#),
            json!([validation("Expected integer, received number")]),
        ),
        (
            "update_watchlists",
            arguments(r#"{"watchlists":[{"watchlistId":9223372036854775808}]}"#),
            json!([validation("Expected integer, received number")]),
        ),
        (
            "update_watchlists",
            json!({"watchlists": [{"watchlistId": 41, "name": "  "}]}),
            json!([{"index": 0, "success": false, "code": "validation_error", "message": "Name is required", "watchlistId": 41}]),
        ),
        (
            "update_watchlists",
            json!({"watchlists": [{"watchlistId": 41}]}),
            json!([{"index": 0, "success": false, "code": "validation_error", "message": "No fields to update.", "watchlistId": 41}]),
        ),
        (
            "reorder_watchlist_items",
            json!({"reorders": [{"movedItemId": 7, "referenceItemId": 8, "position": "before"}]}),
            json!([{"index": 0, "success": false, "code": "validation_error", "message": "watchlistId, movedItemId, referenceItemId, and position are required.", "movedItemId": 7, "referenceItemId": 8}]),
        ),
        ("edit_watchlist_items", json!({"edits": [{}]}), json!([validation("Required")])),
        (
            "edit_watchlist_items",
            arguments(r#"{"edits":[{"watchlistId":1.5,"watchlistItemId":101,"title":"Nope"}]}"#),
            json!([{"index": 0, "success": false, "code": "validation_error", "message": "Expected integer, received number", "watchlistItemId": 101}]),
        ),
        (
            "edit_watchlist_items",
            arguments(r#"{"edits":[{"watchlistId":41,"watchlistItemId":101.5,"title":"Nope"}]}"#),
            json!([{"index": 0, "success": false, "code": "validation_error", "message": "Expected integer, received number", "watchlistId": 41}]),
        ),
        (
            "set_watchlist_items_watched",
            json!({"updates": [{"watchlistItemId": 101}]}),
            json!([{"index": 0, "success": false, "code": "validation_error", "message": "watchlistItemId and isWatched are required.", "watchlistItemId": 101}]),
        ),
        (
            "set_watchlist_items_watched",
            arguments(r#"{"updates":[{"watchlistItemId":1.5,"isWatched":true}]}"#),
            json!([{"index": 0, "success": false, "code": "not_found", "message": "Item not found."}]),
        ),
    ] {
        assert_results(&client.call(tool, args).await, expected);
    }
}

#[tokio::test]
async fn watchlist_batches_gate_shape_before_creating_or_updating() {
    let client = Client::open("watchlist-shape-gate").await;
    let name_before = client.lists.detail(41).await.unwrap().unwrap().watchlist.watchlist.name;

    assert_tool_error(
        &client.call("create_watchlists", json!({"watchlists": [{"name": "Shape Gate Should Not Create", "itemOrderMode": "custom"}, {"name": 1}]})).await,
        "Invalid watchlist input",
    );
    assert!(
        client
            .lists
            .all_summaries()
            .await
            .unwrap()
            .iter()
            .all(|summary| summary.watchlist.name != "Shape Gate Should Not Create")
    );

    assert_tool_error(
        &client.call("update_watchlists", json!({"watchlists": [{"watchlistId": 41, "name": "Renamed By Shape Gate"}, {"watchlistId": 41, "description": 1}]})).await,
        "Invalid watchlist input",
    );
    assert_eq!(client.lists.detail(41).await.unwrap().unwrap().watchlist.watchlist.name, name_before);
}

#[tokio::test]
async fn item_batches_gate_shape_before_mutating() {
    let client = Client::open("item-shape-gate").await;
    let order_before =
        client.lists.detail(41).await.unwrap().unwrap().items.iter().map(|item| item.id).collect::<Vec<_>>();
    let title_before = client.lists.item(41, 101).await.unwrap().unwrap().title;

    assert_tool_error(
        &client.call("reorder_watchlist_items", json!({"reorders": [{"watchlistId": 41, "movedItemId": 101, "referenceItemId": 102, "position": "before"}, {"watchlistId": 41, "movedItemId": 102, "referenceItemId": 101, "position": "sideways"}]})).await,
        "Invalid reorder input",
    );
    assert_eq!(
        client.lists.detail(41).await.unwrap().unwrap().items.iter().map(|item| item.id).collect::<Vec<_>>(),
        order_before
    );

    assert_tool_error(
        &client.call("edit_watchlist_items", json!({"edits": [{"watchlistId": 41, "watchlistItemId": 101, "title": "Should Not Apply"}, {"watchlistId": 41, "watchlistItemId": 101, "title": null}]})).await,
        "Invalid watchlist item edit input",
    );
    assert_eq!(client.lists.item(41, 101).await.unwrap().unwrap().title, title_before);

    assert_tool_error(
        &client.call("set_watchlist_items_watched", json!({"updates": [{"watchlistItemId": 101, "isWatched": true}, {"watchlistItemId": 101, "isWatched": true, "updateWatchlistRecency": 1}]})).await,
        "Invalid watchlist item watched input",
    );
    assert!(!client.lists.item(41, 101).await.unwrap().unwrap().is_watched);
}

#[tokio::test]
async fn skip_watchlists_gates_shape_and_returns_ordered_independent_results() {
    let client = Client::open("skip-batch").await;
    assert_eq!(client.lists.pause_watchlist(41).await.unwrap(), LifecycleOutcome::Updated);
    let paused_position = client.lists.record(41).await.unwrap().unwrap().last_watched_at;
    let open_position = client.lists.record(42).await.unwrap().unwrap().last_watched_at;

    assert_tool_error(
        &client.call("skip_watchlists", json!({"watchlistIds": [41, "later"]})).await,
        "Invalid watchlist input",
    );
    assert_tool_error(
        &client.call("skip_watchlists", json!({"watchlistIds": [42, 41, 999999, 0]})).await,
        "Invalid watchlist input",
    );
    assert_eq!(client.lists.record(42).await.unwrap().unwrap().last_watched_at, open_position);

    let response = client.call("skip_watchlists", json!({"watchlistIds": [42, 41, 999999]})).await;
    assert_results(
        &response,
        json!([
            {"index": 0, "success": true, "code": "skipped", "message": "Watchlist skipped.", "watchlistId": 42},
            {"index": 1, "success": false, "code": "validation_error", "message": "Paused watchlists cannot be skipped.", "watchlistId": 41},
            {"index": 2, "success": false, "code": "not_found", "message": "Watchlist not found.", "watchlistId": 999999}
        ]),
    );
    assert_eq!(client.lists.record(41).await.unwrap().unwrap().last_watched_at, paused_position);
    assert_ne!(client.lists.record(42).await.unwrap().unwrap().last_watched_at, open_position);
    assert!(client.lists.record(41).await.unwrap().unwrap().paused_at.is_some());
}

#[tokio::test]
async fn merge_batches_keep_flattened_outcomes_and_continue_after_validation_errors() {
    let client = Client::open("merge-batch-outcomes").await;
    let response = client
        .call("merge_watchlists", json!({"merges": [null, {"sourceWatchlistIds": [41], "targetWatchlistId": 42}]}))
        .await;

    assert_results(
        &response,
        json!([
            {"index": 0, "success": false, "code": "validation_error", "message": "Expected object, received null"},
            {"index": 1, "success": true, "code": "merged", "message": "Watchlists merged.", "targetWatchlistId": 42, "deletedSourceWatchlistIds": [41]}
        ]),
    );
    assert!(client.lists.record(41).await.unwrap().is_none());
    assert!(client.lists.record(42).await.unwrap().is_some());
}
