//! Wire pin for MCP batch calls.
//!
//! A bad JSON type rejects the whole tool call. A missing or invalid field
//! stays on that entry. These cases are the contract for parsing each entry once.

mod common;

use common::{Fixture, mcp_session, result, rpc};
use janus_v2::Watchlists;
use serde_json::{Value, json};

enum Expected {
    ToolError(&'static str),
    Results(Value),
}

struct CallCase {
    label: &'static str,
    tool: &'static str,
    arguments: Value,
    expected: Expected,
}

fn raw(arguments: &str) -> Value {
    serde_json::from_str(arguments).unwrap()
}

fn tool_error(
    label: &'static str,
    tool: &'static str,
    arguments: Value,
    message: &'static str,
) -> CallCase {
    CallCase {
        label,
        tool,
        arguments,
        expected: Expected::ToolError(message),
    }
}

fn results(label: &'static str, tool: &'static str, arguments: Value, rows: Value) -> CallCase {
    CallCase {
        label,
        tool,
        arguments,
        expected: Expected::Results(rows),
    }
}

fn validation(index: i64, message: &str) -> Value {
    json!({
        "index": index,
        "success": false,
        "code": "validation_error",
        "message": message
    })
}

fn cases() -> Vec<CallCase> {
    let required_reorder = "watchlistId, movedItemId, referenceItemId, and position are required.";
    let required_watched = "watchlistItemId and isWatched are required.";
    vec![
        tool_error(
            "create missing array",
            "create_watchlists",
            json!({}),
            "watchlists must be a non-empty array",
        ),
        tool_error(
            "create empty array",
            "create_watchlists",
            json!({"watchlists": []}),
            "watchlists must be a non-empty array",
        ),
        tool_error(
            "create array of the wrong type",
            "create_watchlists",
            json!({"watchlists": {}}),
            "watchlists must be a non-empty array",
        ),
        tool_error(
            "update missing array",
            "update_watchlists",
            json!({}),
            "watchlists must be a non-empty array",
        ),
        tool_error(
            "reorder empty array",
            "reorder_watchlist_items",
            json!({"reorders": []}),
            "reorders must be a non-empty array",
        ),
        tool_error(
            "edit empty array",
            "edit_watchlist_items",
            json!({"edits": []}),
            "edits must be a non-empty array",
        ),
        tool_error(
            "watched null array",
            "set_watchlist_items_watched",
            json!({"updates": null}),
            "updates must be a non-empty array",
        ),
        tool_error(
            "create rejects a non-object entry",
            "create_watchlists",
            json!({"watchlists": ["nope"]}),
            "Invalid watchlist input",
        ),
        tool_error(
            "create rejects a null name before any row is returned",
            "create_watchlists",
            json!({"watchlists": [{"name": "   "}, {"name": null}]}),
            "Invalid watchlist input",
        ),
        tool_error(
            "create rejects a numeric name",
            "create_watchlists",
            json!({"watchlists": [{"name": 1}]}),
            "Invalid watchlist input",
        ),
        tool_error(
            "create rejects a null description",
            "create_watchlists",
            json!({"watchlists": [{"name": "Named", "description": null}]}),
            "Invalid watchlist input",
        ),
        tool_error(
            "create rejects an unknown order mode",
            "create_watchlists",
            json!({"watchlists": [{"name": "Named", "itemOrderMode": "weekly"}]}),
            "Invalid watchlist input",
        ),
        tool_error(
            "update rejects a string watchlist id",
            "update_watchlists",
            json!({"watchlists": [{"watchlistId": "41", "name": "Renamed"}]}),
            "Invalid watchlist input",
        ),
        tool_error(
            "update rejects a null name",
            "update_watchlists",
            json!({"watchlists": [{"watchlistId": 41, "name": null}]}),
            "Invalid watchlist input",
        ),
        tool_error(
            "update rejects a numeric description",
            "update_watchlists",
            json!({"watchlists": [{"watchlistId": 41, "description": 1}]}),
            "Invalid watchlist input",
        ),
        tool_error(
            "update rejects a bad order mode even after a valid row",
            "update_watchlists",
            json!({"watchlists": [
                {"watchlistId": 41, "name": "Would Rename"},
                {"watchlistId": 41, "itemOrderMode": "sideways"}
            ]}),
            "Invalid watchlist input",
        ),
        tool_error(
            "reorder rejects a fractional watchlist id",
            "reorder_watchlist_items",
            raw(
                r#"{"reorders":[{"watchlistId":1.5,"movedItemId":101,"referenceItemId":102,"position":"before"}]}"#,
            ),
            "Invalid reorder input",
        ),
        tool_error(
            "reorder rejects a whole decimal watchlist id",
            "reorder_watchlist_items",
            raw(
                r#"{"reorders":[{"watchlistId":1.0,"movedItemId":101,"referenceItemId":102,"position":"before"}]}"#,
            ),
            "Invalid reorder input",
        ),
        tool_error(
            "reorder rejects an out-of-range watchlist id",
            "reorder_watchlist_items",
            raw(
                r#"{"reorders":[{"watchlistId":9223372036854775808,"movedItemId":101,"referenceItemId":102,"position":"before"}]}"#,
            ),
            "Invalid reorder input",
        ),
        tool_error(
            "reorder rejects a capitalized position",
            "reorder_watchlist_items",
            json!({"reorders": [{"watchlistId": 41, "movedItemId": 101, "referenceItemId": 102, "position": "Before"}]}),
            "Invalid reorder input",
        ),
        tool_error(
            "reorder rejects a null position",
            "reorder_watchlist_items",
            json!({"reorders": [{"watchlistId": 41, "movedItemId": 101, "referenceItemId": 102, "position": null}]}),
            "Invalid reorder input",
        ),
        tool_error(
            "edit rejects a null title",
            "edit_watchlist_items",
            json!({"edits": [{"watchlistId": 41, "watchlistItemId": 101, "title": null}]}),
            "Invalid watchlist item edit input",
        ),
        tool_error(
            "edit rejects a numeric poster",
            "edit_watchlist_items",
            json!({"edits": [{"watchlistId": 41, "watchlistItemId": 101, "posterImage": 123}]}),
            "Invalid watchlist item edit input",
        ),
        tool_error(
            "edit rejects a string watchlist id",
            "edit_watchlist_items",
            json!({"edits": [{"watchlistId": "41", "watchlistItemId": 101, "title": "Bad"}]}),
            "Invalid watchlist item edit input",
        ),
        tool_error(
            "watched rejects a string flag before any row is returned",
            "set_watchlist_items_watched",
            json!({"updates": [
                {"watchlistItemId": 101, "isWatched": true},
                {"watchlistItemId": 103, "isWatched": "yes"}
            ]}),
            "Invalid watchlist item watched input",
        ),
        tool_error(
            "watched rejects a string recency flag",
            "set_watchlist_items_watched",
            json!({"updates": [{"watchlistItemId": 101, "isWatched": true, "updateWatchlistRecency": "no"}]}),
            "Invalid watchlist item watched input",
        ),
        tool_error(
            "watched rejects a string item id",
            "set_watchlist_items_watched",
            json!({"updates": [{"watchlistItemId": "101", "isWatched": true}]}),
            "Invalid watchlist item watched input",
        ),
        results(
            "create keeps blank names on the entry and ignores unknown fields",
            "create_watchlists",
            json!({"watchlists": [
                {"description": "missing", "extra": true},
                {"name": "   ", "itemOrderMode": "release"}
            ], "ignored": true}),
            json!([
                validation(0, "Name is required"),
                validation(1, "Name is required")
            ]),
        ),
        results(
            "update reports a missing id before other field checks",
            "update_watchlists",
            json!({"watchlists": [{"description": null}]}),
            json!([validation(0, "Required")]),
        ),
        results(
            "update reports a fractional id without echoing it",
            "update_watchlists",
            raw(r#"{"watchlists":[{"watchlistId":1.5,"name":"Nope"}]}"#),
            json!([validation(0, "Expected integer, received number")]),
        ),
        results(
            "update reports an out-of-range id without echoing it",
            "update_watchlists",
            raw(r#"{"watchlists":[{"watchlistId":9223372036854775808}]}"#),
            json!([validation(0, "Expected integer, received number")]),
        ),
        results(
            "update treats a decimal or exponent id as a non-integer",
            "update_watchlists",
            raw(r#"{"watchlists":[{"watchlistId":1.0},{"watchlistId":1e2}]}"#),
            json!([
                validation(0, "Expected integer, received number"),
                validation(1, "Expected integer, received number")
            ]),
        ),
        results(
            "update echoes an integer id for an empty name and for no fields",
            "update_watchlists",
            json!({"watchlists": [
                {"watchlistId": 41, "name": "  "},
                {"watchlistId": 41}
            ]}),
            json!([
                {
                    "index": 0,
                    "success": false,
                    "code": "validation_error",
                    "message": "Name is required",
                    "watchlistId": 41
                },
                {
                    "index": 1,
                    "success": false,
                    "code": "validation_error",
                    "message": "No fields to update.",
                    "watchlistId": 41
                }
            ]),
        ),
        results(
            "update not found still echoes the id",
            "update_watchlists",
            json!({"watchlists": [{"watchlistId": 999999, "name": "Missing"}]}),
            json!([{
                "index": 0,
                "success": false,
                "code": "not_found",
                "message": "Watchlist not found.",
                "watchlistId": 999999
            }]),
        ),
        results(
            "reorder missing fields echo only the integers that were present",
            "reorder_watchlist_items",
            json!({"reorders": [
                {},
                {"movedItemId": 7, "referenceItemId": 8, "position": "before"},
                {"watchlistId": 41, "movedItemId": 101, "referenceItemId": 102}
            ]}),
            json!([
                validation(0, required_reorder),
                {
                    "index": 1,
                    "success": false,
                    "code": "validation_error",
                    "message": required_reorder,
                    "movedItemId": 7,
                    "referenceItemId": 8
                },
                {
                    "index": 2,
                    "success": false,
                    "code": "validation_error",
                    "message": required_reorder,
                    "watchlistId": 41,
                    "movedItemId": 101,
                    "referenceItemId": 102
                }
            ]),
        ),
        results(
            "reorder not found echoes every id",
            "reorder_watchlist_items",
            json!({"reorders": [{
                "watchlistId": 999999,
                "movedItemId": 1,
                "referenceItemId": 2,
                "position": "after"
            }]}),
            json!([{
                "index": 0,
                "success": false,
                "code": "not_found",
                "message": "Watchlist not found.",
                "watchlistId": 999999,
                "movedItemId": 1,
                "referenceItemId": 2
            }]),
        ),
        results(
            "edit missing id and fractional id stay on the entry",
            "edit_watchlist_items",
            raw(
                r#"{"edits":[{},{"watchlistId":1.5,"watchlistItemId":101,"title":"Nope"},{"watchlistId":41,"watchlistItemId":101.5,"title":"Nope"}]}"#,
            ),
            json!([
                validation(0, "Required"),
                {
                    "index": 1,
                    "success": false,
                    "code": "validation_error",
                    "message": "Expected integer, received number",
                    "watchlistItemId": 101
                },
                {
                    "index": 2,
                    "success": false,
                    "code": "validation_error",
                    "message": "Expected integer, received number",
                    "watchlistId": 41
                }
            ]),
        ),
        results(
            "edit field failures echo both ids",
            "edit_watchlist_items",
            json!({"edits": [
                {"watchlistId": 41, "watchlistItemId": 101},
                {"watchlistId": 41, "watchlistItemId": 101, "title": "   "},
                {"watchlistId": 41, "watchlistItemId": 101, "releaseDate": ""},
                {"watchlistId": 41, "watchlistItemId": 101, "posterImage": ""}
            ]}),
            json!([
                {
                    "index": 0,
                    "success": false,
                    "code": "validation_error",
                    "message": "No fields to update.",
                    "watchlistId": 41,
                    "watchlistItemId": 101
                },
                {
                    "index": 1,
                    "success": false,
                    "code": "validation_error",
                    "message": "Title is required.",
                    "watchlistId": 41,
                    "watchlistItemId": 101
                },
                {
                    "index": 2,
                    "success": false,
                    "code": "validation_error",
                    "message": "Release date must be YYYY or YYYY-MM-DD.",
                    "watchlistId": 41,
                    "watchlistItemId": 101
                },
                {
                    "index": 3,
                    "success": false,
                    "code": "validation_error",
                    "message": "Poster image must be an HTTPS URL or a provider path beginning with /.",
                    "watchlistId": 41,
                    "watchlistItemId": 101
                }
            ]),
        ),
        results(
            "edit not found echoes both ids",
            "edit_watchlist_items",
            json!({"edits": [{
                "watchlistId": 41,
                "watchlistItemId": 999999,
                "title": "Missing"
            }]}),
            json!([{
                "index": 0,
                "success": false,
                "code": "not_found",
                "message": "Watchlist item not found.",
                "watchlistId": 41,
                "watchlistItemId": 999999
            }]),
        ),
        results(
            "watched missing flag echoes an integer id and a fractional id does not",
            "set_watchlist_items_watched",
            raw(
                r#"{"updates":[{},{"watchlistItemId":101},{"isWatched":false},{"watchlistItemId":1.5},{"watchlistItemId":1.5,"isWatched":true}]}"#,
            ),
            json!([
                validation(0, required_watched),
                {
                    "index": 1,
                    "success": false,
                    "code": "validation_error",
                    "message": required_watched,
                    "watchlistItemId": 101
                },
                validation(2, required_watched),
                validation(3, required_watched),
                {
                    "index": 4,
                    "success": false,
                    "code": "not_found",
                    "message": "Item not found."
                }
            ]),
        ),
    ]
}

async fn call_tool(
    app: &axum::Router,
    session: &str,
    id: i64,
    tool: &str,
    arguments: Value,
) -> Value {
    result(
        rpc(
            app,
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": {"name": tool, "arguments": arguments}
            }),
            Some(session),
        )
        .await,
    )
    .await
}

fn assert_tool_error(response: &Value, message: &str, label: &str) {
    assert_eq!(response["isError"], true, "{label}: {response}");
    assert_eq!(
        response["content"][0]["type"], "text",
        "{label}: {response}"
    );
    assert_eq!(
        response["content"][0]["text"], message,
        "{label}: {response}"
    );
    assert!(
        response.get("structuredContent").is_none() || response["structuredContent"].is_null(),
        "{label}: {response}"
    );
}

#[tokio::test]
async fn batch_calls_keep_shape_errors_off_the_row_and_field_errors_on_it() {
    let fixture = Fixture::v1().await;
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());
    let session = mcp_session(&app, "batch-wire").await;

    for (index, case) in cases().into_iter().enumerate() {
        let response = call_tool(&app, &session, index as i64 + 2, case.tool, case.arguments).await;
        match case.expected {
            Expected::ToolError(message) => assert_tool_error(&response, message, case.label),
            Expected::Results(rows) => {
                assert_ne!(
                    response.get("isError"),
                    Some(&json!(true)),
                    "{}: {response}",
                    case.label
                );
                assert_eq!(
                    response["structuredContent"]["results"], rows,
                    "{}",
                    case.label
                );
            }
        }
    }
}

#[tokio::test]
async fn shape_error_does_not_apply_earlier_entries() {
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let app = janus_v2::database_router(lists.0.clone());
    let session = mcp_session(&app, "batch-wire-atomic").await;

    let name_before = lists
        .detail(41)
        .await
        .unwrap()
        .unwrap()
        .watchlist
        .watchlist
        .name;
    let title_before = lists.item(41, 101).await.unwrap().unwrap().title;
    let order_before = lists
        .detail(41)
        .await
        .unwrap()
        .unwrap()
        .items
        .iter()
        .map(|item| item.id)
        .collect::<Vec<_>>();
    assert_eq!(order_before, vec![102, 101, 103]);
    assert!(!lists.item(41, 101).await.unwrap().unwrap().is_watched);

    let rejected_create = call_tool(
        &app,
        &session,
        2,
        "create_watchlists",
        json!({"watchlists": [
            {"name": "Shape Gate Should Not Create", "itemOrderMode": "custom"},
            {"name": 1}
        ]}),
    )
    .await;
    assert_tool_error(&rejected_create, "Invalid watchlist input", "create");
    assert!(
        lists
            .all_summaries()
            .await
            .unwrap()
            .iter()
            .all(|summary| summary.watchlist.name != "Shape Gate Should Not Create")
    );

    let rejected_update = call_tool(
        &app,
        &session,
        3,
        "update_watchlists",
        json!({"watchlists": [
            {"watchlistId": 41, "name": "Renamed By Shape Gate"},
            {"watchlistId": 41, "description": 1}
        ]}),
    )
    .await;
    assert_tool_error(&rejected_update, "Invalid watchlist input", "update");
    assert_eq!(
        lists
            .detail(41)
            .await
            .unwrap()
            .unwrap()
            .watchlist
            .watchlist
            .name,
        name_before
    );

    let rejected_reorder = call_tool(
        &app,
        &session,
        4,
        "reorder_watchlist_items",
        json!({"reorders": [
            {"watchlistId": 41, "movedItemId": 101, "referenceItemId": 102, "position": "before"},
            {"watchlistId": 41, "movedItemId": 102, "referenceItemId": 101, "position": "sideways"}
        ]}),
    )
    .await;
    assert_tool_error(&rejected_reorder, "Invalid reorder input", "reorder");
    assert_eq!(
        lists
            .detail(41)
            .await
            .unwrap()
            .unwrap()
            .items
            .iter()
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        order_before
    );

    let rejected_edit = call_tool(
        &app,
        &session,
        5,
        "edit_watchlist_items",
        json!({"edits": [
            {"watchlistId": 41, "watchlistItemId": 101, "title": "Should Not Apply"},
            {"watchlistId": 41, "watchlistItemId": 101, "title": null}
        ]}),
    )
    .await;
    assert_tool_error(&rejected_edit, "Invalid watchlist item edit input", "edit");
    assert_eq!(
        lists.item(41, 101).await.unwrap().unwrap().title,
        title_before
    );

    let rejected_watched = call_tool(
        &app,
        &session,
        6,
        "set_watchlist_items_watched",
        json!({"updates": [
            {"watchlistItemId": 101, "isWatched": true},
            {"watchlistItemId": 101, "isWatched": true, "updateWatchlistRecency": 1}
        ]}),
    )
    .await;
    assert_tool_error(
        &rejected_watched,
        "Invalid watchlist item watched input",
        "watched",
    );
    assert!(!lists.item(41, 101).await.unwrap().unwrap().is_watched);
}
