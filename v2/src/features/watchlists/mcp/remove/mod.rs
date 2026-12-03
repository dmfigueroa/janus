mod payloads;

use super::{McpCallError, object_schema, output_schema};
use crate::features::watchlists::{RemovalResult, Watchlists};
use futures::stream::{self, StreamExt};
use payloads::{
    BatchEnvelope, BatchResult, ConfirmedTarget, ItemRemoval, ParentRemoval, RemovalCommand,
    RemovalOutcome, RemovalsArgs,
};
use rmcp::model::{Tool, ToolAnnotations};
use sea_orm::DbErr;
use serde_json::{Map, Value, json};
use std::{
    borrow::Cow,
    future::Future,
    sync::{Arc, LazyLock},
};

#[derive(Clone, Copy)]
enum RemoveOperation {
    Items,
    Parents,
}

pub struct Contract {
    tool: Tool,
    operation: RemoveOperation,
}

static CONTRACTS: LazyLock<[Contract; 2]> = LazyLock::new(build_contracts);

pub(in crate::features::watchlists::mcp) fn tools() -> Vec<Tool> {
    CONTRACTS
        .iter()
        .map(|contract| contract.tool.clone())
        .collect()
}

pub(in crate::features::watchlists::mcp) fn tool(name: &str) -> Option<Tool> {
    contract(name).map(|contract| contract.tool.clone())
}

pub fn contract(name: &str) -> Option<&'static Contract> {
    CONTRACTS.iter().find(|contract| contract.tool.name == name)
}

fn build_contracts() -> [Contract; 2] {
    let destructive = ToolAnnotations::new()
        .read_only(false)
        .destructive(true)
        .idempotent(false);
    [
        Contract {
            tool: Tool::new(
                "remove_watchlist_items",
                "Remove one or more individual watchlist items from a watchlist by their stable internal Janus watchlist item ID. Each removal targets a single item within an explicit watchlist and never removes sibling items or every item belonging to a parent; it is processed independently and returns an ordered result. This is irreversible; removed items cannot be restored. To remove every item of a series or other parent, use remove_watchlist_parents instead.",
                removals_input_schema(json!({
                    "watchlistId": { "type": "integer" },
                    "watchlistItemId": { "type": "integer" },
                })),
            )
            .with_title("Remove watchlist items")
            .with_annotations(destructive.clone())
            .with_raw_output_schema(removals_output_schema("watchlistItemId", "number")),
            operation: RemoveOperation::Items,
        },
        Contract {
            tool: Tool::new(
                "remove_watchlist_parents",
                "Remove every watchlist item belonging to one or more parents, such as all episodes of a TV series, from an explicit watchlist. Each removal targets a watchlist and parent identity and is processed independently, returning an ordered result that reports the parent and the number of items removed. This is irreversible and removes all items of the selected parent; it is distinct from remove_watchlist_items, which removes a single item at a time.",
                removals_input_schema(json!({
                    "watchlistId": { "type": "integer" },
                    "parentId": { "type": "string" },
                })),
            )
            .with_title("Remove whole watchlist parent groups")
            .with_annotations(destructive)
            .with_raw_output_schema(removals_output_schema("parentId", "string")),
            operation: RemoveOperation::Parents,
        },
    ]
}

fn removals_input_schema(item_properties: Value) -> Map<String, Value> {
    object_schema(
        json!({
            "removals": {
                "type": "array",
                "minItems": 1,
                "items": { "type": "object", "properties": item_properties },
            }
        }),
        json!(["removals"]),
    )
}

fn removals_output_schema(target_key: &str, target_type: &str) -> Arc<Map<String, Value>> {
    let properties = Map::from_iter([
        ("index".into(), json!({ "type": "integer", "minimum": 0 })),
        ("success".into(), json!({ "type": "boolean" })),
        ("code".into(), json!({ "type": "string" })),
        ("message".into(), json!({ "type": "string" })),
        ("watchlistId".into(), json!({ "type": "number" })),
        ("affectedCount".into(), json!({ "type": "number" })),
        (target_key.into(), json!({ "type": target_type })),
    ]);
    output_schema(
        json!({
            "results": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": properties,
                    "required": ["index", "success", "code", "message"],
                },
            }
        }),
        Some(json!(["results"])),
    )
}

pub(in crate::features::watchlists::mcp) async fn call(
    lists: &Watchlists,
    contract: &Contract,
    arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    let tool_name = contract.tool.name.as_ref();
    match contract.operation {
        RemoveOperation::Items => {
            run_removals(tool_name, arguments, |command: ItemRemoval| async move {
                let result = lists
                    .remove_item(command.watchlist_id, command.item_id)
                    .await?;
                Ok(RemovalOutcome::removed(
                    command.watchlist_id,
                    ConfirmedTarget::Item {
                        watchlist_item_id: command.item_id,
                    },
                    result.removed_count,
                    Cow::Borrowed(RemovalResult::item_message()),
                ))
            })
            .await
        }
        RemoveOperation::Parents => {
            run_removals(tool_name, arguments, |command: ParentRemoval| async move {
                let result = lists
                    .remove_parent(command.watchlist_id, &command.parent_id)
                    .await?;
                Ok(RemovalOutcome::removed(
                    command.watchlist_id,
                    ConfirmedTarget::Parent {
                        parent_id: command.parent_id,
                    },
                    result.removed_count,
                    Cow::Owned(result.parent_message()),
                ))
            })
            .await
        }
    }
}

async fn run_removals<Command, F, Fut>(
    tool_name: &str,
    arguments: Map<String, Value>,
    execute: F,
) -> Result<Value, McpCallError>
where
    Command: RemovalCommand,
    F: Fn(Command) -> Fut,
    Fut: Future<Output = Result<RemovalOutcome, DbErr>>,
{
    let args: RemovalsArgs<Command::Input> = serde_json::from_value(Value::Object(arguments))
        .ok()
        .filter(|parsed: &RemovalsArgs<Command::Input>| !parsed.removals.is_empty())
        .ok_or_else(|| {
            McpCallError::InvalidRequest(format!(
                "Invalid arguments for tool {tool_name}: removals must be a non-empty array."
            ))
        })?;
    let execute = &execute;
    let results = stream::iter(args.removals.into_iter().enumerate())
        .then(|(index, input)| async move {
            let outcome = match input.into_entry().map(Command::try_from) {
                None => RemovalOutcome::internal_error(),
                Some(Err(validation_error)) => validation_error,
                Some(Ok(command)) => execute(command).await.unwrap_or_else(|error| {
                    eprintln!("MCP {tool_name} database error at index {index}: {error}");
                    RemovalOutcome::internal_error()
                }),
            };
            BatchResult { index, outcome }
        })
        .collect()
        .await;
    serde_json::to_value(BatchEnvelope { results })
        .map_err(|error| McpCallError::Failure(error.to_string()))
}
