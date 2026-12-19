use crate::common;

use common::{Fixture, mcp_session, result, rpc};
use janus_v2::{LifecycleOutcome, Watchlists};
use serde_json::{Value, json};

struct Client {
    lists: Watchlists,
    app: axum::Router,
    session: String,
    _fixture: Fixture,
}

impl Client {
    async fn open(name: &str) -> Self {
        let fixture = Fixture::v1().await;
        let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
        let app = janus_v2::database_router(lists.0.clone());
        let session = mcp_session(&app, name).await;
        Self {
            lists,
            app,
            session,
            _fixture: fixture,
        }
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
    assert!(
        response.get("structuredContent").is_none() || response["structuredContent"].is_null(),
        "{response}"
    );
}

fn assert_results(response: &Value, rows: Value) {
    assert_ne!(response.get("isError"), Some(&json!(true)), "{response}");
    assert_eq!(response["structuredContent"]["results"], rows, "{response}");
}

fn validation(message: &str) -> Value {
    json!({
        "index": 0,
        "success": false,
        "code": "validation_error",
        "message": message
    })
}

#[tokio::test]
async fn create_watchlists_requires_a_non_empty_array() {
    let client = Client::open("create-array").await;
    let response = client.call("create_watchlists", json!({})).await;
    assert_tool_error(&response, "watchlists must be a non-empty array");
}

#[tokio::test]
async fn update_watchlists_requires_a_non_empty_array() {
    let client = Client::open("update-array").await;
    let response = client
        .call("update_watchlists", json!({"watchlists": []}))
        .await;
    assert_tool_error(&response, "watchlists must be a non-empty array");
}

#[tokio::test]
async fn reorder_watchlist_items_requires_a_non_empty_array() {
    let client = Client::open("reorder-array").await;
    let response = client
        .call("reorder_watchlist_items", json!({"reorders": {}}))
        .await;
    assert_tool_error(&response, "reorders must be a non-empty array");
}

#[tokio::test]
async fn edit_watchlist_items_requires_a_non_empty_array() {
    let client = Client::open("edit-array").await;
    let response = client
        .call("edit_watchlist_items", json!({"edits": []}))
        .await;
    assert_tool_error(&response, "edits must be a non-empty array");
}

#[tokio::test]
async fn set_watchlist_items_watched_requires_a_non_empty_array() {
    let client = Client::open("watched-array").await;
    let response = client
        .call("set_watchlist_items_watched", json!({"updates": null}))
        .await;
    assert_tool_error(&response, "updates must be a non-empty array");
}

#[tokio::test]
async fn create_watchlists_rejects_a_non_string_name() {
    let client = Client::open("create-name-type").await;
    let response = client
        .call("create_watchlists", json!({"watchlists": [{"name": null}]}))
        .await;
    assert_tool_error(&response, "Invalid watchlist input");
}

#[tokio::test]
async fn create_watchlists_rejects_a_null_description() {
    let client = Client::open("create-description-type").await;
    let response = client
        .call(
            "create_watchlists",
            json!({"watchlists": [{"name": "Named", "description": null}]}),
        )
        .await;
    assert_tool_error(&response, "Invalid watchlist input");
}

#[tokio::test]
async fn create_watchlists_rejects_an_unknown_order_mode() {
    let client = Client::open("create-order-mode").await;
    let response = client
        .call(
            "create_watchlists",
            json!({"watchlists": [{"name": "Named", "itemOrderMode": "weekly"}]}),
        )
        .await;
    assert_tool_error(&response, "Invalid watchlist input");
}

#[tokio::test]
async fn create_watchlists_keeps_a_blank_name_on_the_entry() {
    let client = Client::open("create-blank-name").await;
    let response = client
        .call(
            "create_watchlists",
            json!({"watchlists": [{"name": "   ", "extra": true}], "ignored": true}),
        )
        .await;
    assert_results(&response, json!([validation("Name is required")]));
}

#[tokio::test]
async fn update_watchlists_rejects_a_non_number_id() {
    let client = Client::open("update-id-type").await;
    let response = client
        .call(
            "update_watchlists",
            json!({"watchlists": [{"watchlistId": "41", "name": "Renamed"}]}),
        )
        .await;
    assert_tool_error(&response, "Invalid watchlist input");
}

#[tokio::test]
async fn update_watchlists_rejects_a_null_name() {
    let client = Client::open("update-name-type").await;
    let response = client
        .call(
            "update_watchlists",
            json!({"watchlists": [{"watchlistId": 41, "name": null}]}),
        )
        .await;
    assert_tool_error(&response, "Invalid watchlist input");
}

#[tokio::test]
async fn update_watchlists_rejects_a_non_string_description() {
    let client = Client::open("update-description-type").await;
    let response = client
        .call(
            "update_watchlists",
            json!({"watchlists": [{"watchlistId": 41, "description": 1}]}),
        )
        .await;
    assert_tool_error(&response, "Invalid watchlist input");
}

#[tokio::test]
async fn update_watchlists_rejects_an_unknown_order_mode() {
    let client = Client::open("update-order-mode").await;
    let response = client
        .call(
            "update_watchlists",
            json!({"watchlists": [{"watchlistId": 41, "itemOrderMode": "sideways"}]}),
        )
        .await;
    assert_tool_error(&response, "Invalid watchlist input");
}

#[tokio::test]
async fn update_watchlists_reports_a_missing_id_on_the_entry() {
    let client = Client::open("update-missing-id").await;
    let response = client
        .call(
            "update_watchlists",
            json!({"watchlists": [{"description": null}]}),
        )
        .await;
    assert_results(&response, json!([validation("Required")]));
}

#[tokio::test]
async fn update_watchlists_reports_a_decimal_id_on_the_entry() {
    let client = Client::open("update-decimal-id").await;
    let response = client
        .call(
            "update_watchlists",
            arguments(r#"{"watchlists":[{"watchlistId":1.0,"name":"Nope"}]}"#),
        )
        .await;
    assert_results(
        &response,
        json!([validation("Expected integer, received number")]),
    );
}

#[tokio::test]
async fn update_watchlists_reports_an_out_of_range_id_on_the_entry() {
    let client = Client::open("update-huge-id").await;
    let response = client
        .call(
            "update_watchlists",
            arguments(r#"{"watchlists":[{"watchlistId":9223372036854775808}]}"#),
        )
        .await;
    assert_results(
        &response,
        json!([validation("Expected integer, received number")]),
    );
}

#[tokio::test]
async fn update_watchlists_rejects_an_empty_name_on_the_entry() {
    let client = Client::open("update-empty-name").await;
    let response = client
        .call(
            "update_watchlists",
            json!({"watchlists": [{"watchlistId": 41, "name": "  "}]}),
        )
        .await;
    assert_results(
        &response,
        json!([{
            "index": 0,
            "success": false,
            "code": "validation_error",
            "message": "Name is required",
            "watchlistId": 41
        }]),
    );
}

#[tokio::test]
async fn update_watchlists_rejects_an_id_with_no_fields_on_the_entry() {
    let client = Client::open("update-no-fields").await;
    let response = client
        .call(
            "update_watchlists",
            json!({"watchlists": [{"watchlistId": 41}]}),
        )
        .await;
    assert_results(
        &response,
        json!([{
            "index": 0,
            "success": false,
            "code": "validation_error",
            "message": "No fields to update.",
            "watchlistId": 41
        }]),
    );
}

#[tokio::test]
async fn reorder_watchlist_items_rejects_a_decimal_id() {
    let client = Client::open("reorder-decimal-id").await;
    let response = client
        .call(
            "reorder_watchlist_items",
            arguments(
                r#"{"reorders":[{"watchlistId":1.0,"movedItemId":101,"referenceItemId":102,"position":"before"}]}"#,
            ),
        )
        .await;
    assert_tool_error(&response, "Invalid reorder input");
}

#[tokio::test]
async fn reorder_watchlist_items_rejects_an_out_of_range_id() {
    let client = Client::open("reorder-huge-id").await;
    let response = client
        .call(
            "reorder_watchlist_items",
            arguments(
                r#"{"reorders":[{"watchlistId":9223372036854775808,"movedItemId":101,"referenceItemId":102,"position":"before"}]}"#,
            ),
        )
        .await;
    assert_tool_error(&response, "Invalid reorder input");
}

#[tokio::test]
async fn reorder_watchlist_items_rejects_a_position_outside_before_or_after() {
    let client = Client::open("reorder-position").await;
    let response = client
        .call(
            "reorder_watchlist_items",
            json!({"reorders": [{
                "watchlistId": 41,
                "movedItemId": 101,
                "referenceItemId": 102,
                "position": "Before"
            }]}),
        )
        .await;
    assert_tool_error(&response, "Invalid reorder input");
}

#[tokio::test]
async fn reorder_watchlist_items_echoes_only_the_integer_ids_that_were_present() {
    let client = Client::open("reorder-echo-ids").await;
    let response = client
        .call(
            "reorder_watchlist_items",
            json!({"reorders": [{
                "movedItemId": 7,
                "referenceItemId": 8,
                "position": "before"
            }]}),
        )
        .await;
    let message = "watchlistId, movedItemId, referenceItemId, and position are required.";
    assert_results(
        &response,
        json!([{
            "index": 0,
            "success": false,
            "code": "validation_error",
            "message": message,
            "movedItemId": 7,
            "referenceItemId": 8
        }]),
    );
}

#[tokio::test]
async fn edit_watchlist_items_rejects_a_null_title() {
    let client = Client::open("edit-null-title").await;
    let response = client
        .call(
            "edit_watchlist_items",
            json!({"edits": [{
                "watchlistId": 41,
                "watchlistItemId": 101,
                "title": null
            }]}),
        )
        .await;
    assert_tool_error(&response, "Invalid watchlist item edit input");
}

#[tokio::test]
async fn edit_watchlist_items_reports_a_missing_id_on_the_entry() {
    let client = Client::open("edit-missing-id").await;
    let response = client
        .call("edit_watchlist_items", json!({"edits": [{}]}))
        .await;
    assert_results(&response, json!([validation("Required")]));
}

#[tokio::test]
async fn edit_watchlist_items_echoes_the_item_id_when_the_watchlist_id_is_not_an_integer() {
    let client = Client::open("edit-fractional-watchlist").await;
    let response = client
        .call(
            "edit_watchlist_items",
            arguments(r#"{"edits":[{"watchlistId":1.5,"watchlistItemId":101,"title":"Nope"}]}"#),
        )
        .await;
    assert_results(
        &response,
        json!([{
            "index": 0,
            "success": false,
            "code": "validation_error",
            "message": "Expected integer, received number",
            "watchlistItemId": 101
        }]),
    );
}

#[tokio::test]
async fn edit_watchlist_items_echoes_the_watchlist_id_when_the_item_id_is_not_an_integer() {
    let client = Client::open("edit-fractional-item").await;
    let response = client
        .call(
            "edit_watchlist_items",
            arguments(r#"{"edits":[{"watchlistId":41,"watchlistItemId":101.5,"title":"Nope"}]}"#),
        )
        .await;
    assert_results(
        &response,
        json!([{
            "index": 0,
            "success": false,
            "code": "validation_error",
            "message": "Expected integer, received number",
            "watchlistId": 41
        }]),
    );
}

#[tokio::test]
async fn set_watchlist_items_watched_rejects_a_string_flag() {
    let client = Client::open("watched-flag-type").await;
    let response = client
        .call(
            "set_watchlist_items_watched",
            json!({"updates": [{"watchlistItemId": 101, "isWatched": "yes"}]}),
        )
        .await;
    assert_tool_error(&response, "Invalid watchlist item watched input");
}

#[tokio::test]
async fn set_watchlist_items_watched_reports_a_missing_flag_on_the_entry() {
    let client = Client::open("watched-missing-flag").await;
    let response = client
        .call(
            "set_watchlist_items_watched",
            json!({"updates": [{"watchlistItemId": 101}]}),
        )
        .await;
    assert_results(
        &response,
        json!([{
            "index": 0,
            "success": false,
            "code": "validation_error",
            "message": "watchlistItemId and isWatched are required.",
            "watchlistItemId": 101
        }]),
    );
}

#[tokio::test]
async fn set_watchlist_items_watched_reports_a_decimal_id_as_not_found() {
    let client = Client::open("watched-decimal-id").await;
    let response = client
        .call(
            "set_watchlist_items_watched",
            arguments(r#"{"updates":[{"watchlistItemId":1.5,"isWatched":true}]}"#),
        )
        .await;
    assert_results(
        &response,
        json!([{
            "index": 0,
            "success": false,
            "code": "not_found",
            "message": "Item not found."
        }]),
    );
}

#[tokio::test]
async fn create_watchlists_does_not_insert_when_a_later_entry_has_a_bad_type() {
    let client = Client::open("create-no-insert").await;
    let response = client
        .call(
            "create_watchlists",
            json!({"watchlists": [
                {"name": "Shape Gate Should Not Create", "itemOrderMode": "custom"},
                {"name": 1}
            ]}),
        )
        .await;
    assert_tool_error(&response, "Invalid watchlist input");
    assert!(
        client
            .lists
            .all_summaries()
            .await
            .unwrap()
            .iter()
            .all(|summary| summary.watchlist.name != "Shape Gate Should Not Create")
    );
}

#[tokio::test]
async fn update_watchlists_does_not_rename_when_a_later_entry_has_a_bad_type() {
    let client = Client::open("update-no-rename").await;
    let name_before = client
        .lists
        .detail(41)
        .await
        .unwrap()
        .unwrap()
        .watchlist
        .watchlist
        .name;
    let response = client
        .call(
            "update_watchlists",
            json!({"watchlists": [
                {"watchlistId": 41, "name": "Renamed By Shape Gate"},
                {"watchlistId": 41, "description": 1}
            ]}),
        )
        .await;
    assert_tool_error(&response, "Invalid watchlist input");
    assert_eq!(
        client
            .lists
            .detail(41)
            .await
            .unwrap()
            .unwrap()
            .watchlist
            .watchlist
            .name,
        name_before
    );
}

#[tokio::test]
async fn reorder_watchlist_items_does_not_move_when_a_later_entry_has_a_bad_position() {
    let client = Client::open("reorder-no-move").await;
    let order_before = item_ids(&client, 41).await;
    assert_eq!(order_before, vec![102, 101, 103]);
    let response = client
        .call(
            "reorder_watchlist_items",
            json!({"reorders": [
                {
                    "watchlistId": 41,
                    "movedItemId": 101,
                    "referenceItemId": 102,
                    "position": "before"
                },
                {
                    "watchlistId": 41,
                    "movedItemId": 102,
                    "referenceItemId": 101,
                    "position": "sideways"
                }
            ]}),
        )
        .await;
    assert_tool_error(&response, "Invalid reorder input");
    assert_eq!(item_ids(&client, 41).await, order_before);
}

#[tokio::test]
async fn edit_watchlist_items_does_not_change_a_title_when_a_later_entry_has_a_bad_type() {
    let client = Client::open("edit-no-title").await;
    let title_before = client.lists.item(41, 101).await.unwrap().unwrap().title;
    let response = client
        .call(
            "edit_watchlist_items",
            json!({"edits": [
                {"watchlistId": 41, "watchlistItemId": 101, "title": "Should Not Apply"},
                {"watchlistId": 41, "watchlistItemId": 101, "title": null}
            ]}),
        )
        .await;
    assert_tool_error(&response, "Invalid watchlist item edit input");
    assert_eq!(
        client.lists.item(41, 101).await.unwrap().unwrap().title,
        title_before
    );
}

#[tokio::test]
async fn set_watchlist_items_watched_does_not_mark_watched_when_a_later_entry_has_a_bad_type() {
    let client = Client::open("watched-no-write").await;
    assert!(
        !client
            .lists
            .item(41, 101)
            .await
            .unwrap()
            .unwrap()
            .is_watched
    );
    let response = client
        .call(
            "set_watchlist_items_watched",
            json!({"updates": [
                {"watchlistItemId": 101, "isWatched": true},
                {"watchlistItemId": 101, "isWatched": true, "updateWatchlistRecency": 1}
            ]}),
        )
        .await;
    assert_tool_error(&response, "Invalid watchlist item watched input");
    assert!(
        !client
            .lists
            .item(41, 101)
            .await
            .unwrap()
            .unwrap()
            .is_watched
    );
}

#[tokio::test]
async fn skip_watchlists_requires_a_non_empty_array() {
    let client = Client::open("skip-array").await;
    let response = client
        .call("skip_watchlists", json!({"watchlistIds": []}))
        .await;
    assert_tool_error(&response, "watchlistIds must be a non-empty array");
}

#[tokio::test]
async fn skip_watchlists_rejects_a_bad_id_before_any_skip() {
    let client = Client::open("skip-shape").await;
    let before = client
        .lists
        .record(41)
        .await
        .unwrap()
        .unwrap()
        .last_watched_at;
    let response = client
        .call("skip_watchlists", json!({"watchlistIds": [41, "later"]}))
        .await;
    assert_tool_error(&response, "Invalid watchlist input");
    assert_eq!(
        client
            .lists
            .record(41)
            .await
            .unwrap()
            .unwrap()
            .last_watched_at,
        before
    );
}

#[tokio::test]
async fn skip_watchlists_returns_ordered_independent_results() {
    let client = Client::open("skip-batch").await;
    assert_eq!(
        client.lists.pause_watchlist(41).await.unwrap(),
        LifecycleOutcome::Updated
    );
    let paused_position = client
        .lists
        .record(41)
        .await
        .unwrap()
        .unwrap()
        .last_watched_at;
    let open_position = client
        .lists
        .record(42)
        .await
        .unwrap()
        .unwrap()
        .last_watched_at;
    let response = client
        .call(
            "skip_watchlists",
            json!({"watchlistIds": [42, 41, 999999, 0]}),
        )
        .await;
    assert_tool_error(&response, "Invalid watchlist input");
    assert_eq!(
        client
            .lists
            .record(42)
            .await
            .unwrap()
            .unwrap()
            .last_watched_at,
        open_position
    );

    let response = client
        .call("skip_watchlists", json!({"watchlistIds": [42, 41, 999999]}))
        .await;
    assert_results(
        &response,
        json!([
            {
                "index": 0,
                "success": true,
                "code": "skipped",
                "message": "Watchlist skipped.",
                "watchlistId": 42
            },
            {
                "index": 1,
                "success": false,
                "code": "validation_error",
                "message": "Paused watchlists cannot be skipped.",
                "watchlistId": 41
            },
            {
                "index": 2,
                "success": false,
                "code": "not_found",
                "message": "Watchlist not found.",
                "watchlistId": 999999
            }
        ]),
    );
    assert_eq!(
        client
            .lists
            .record(41)
            .await
            .unwrap()
            .unwrap()
            .last_watched_at,
        paused_position
    );
    assert_ne!(
        client
            .lists
            .record(42)
            .await
            .unwrap()
            .unwrap()
            .last_watched_at,
        open_position
    );
    assert!(
        client
            .lists
            .record(41)
            .await
            .unwrap()
            .unwrap()
            .paused_at
            .is_some()
    );
}

async fn item_ids(client: &Client, watchlist_id: i64) -> Vec<i64> {
    client
        .lists
        .detail(watchlist_id)
        .await
        .unwrap()
        .unwrap()
        .items
        .iter()
        .map(|item| item.id)
        .collect()
}

#[tokio::test]
async fn merge_batches_keep_flattened_outcomes_and_continue_after_validation_errors() {
    let client = Client::open("merge-batch-outcomes").await;
    let response = client
        .call(
            "merge_watchlists",
            json!({"merges": [
                null,
                {"sourceWatchlistIds": [41], "targetWatchlistId": 42}
            ]}),
        )
        .await;

    assert_results(
        &response,
        json!([
            {
                "index": 0,
                "success": false,
                "code": "validation_error",
                "message": "Expected object, received null"
            },
            {
                "index": 1,
                "success": true,
                "code": "merged",
                "message": "Watchlists merged.",
                "targetWatchlistId": 42,
                "deletedSourceWatchlistIds": [41]
            }
        ]),
    );
    assert!(client.lists.record(41).await.unwrap().is_none());
    assert!(client.lists.record(42).await.unwrap().is_some());
}
