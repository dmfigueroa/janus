mod payloads;

use super::batch::{BatchEnvelope, IndexedResult};
use super::{StructuredEnvelope, WatchlistMcp, object_schema, output_schema};
use crate::features::watchlists::remove::{remove_item_in, remove_parent_in};
use crate::features::watchlists::storage::{bump_revision, immediate};
use crate::features::watchlists::{RemovalResult, Watchlists};
use futures::future::BoxFuture;
use payloads::{
    ConfirmedTarget, ItemRemoval, ParentRemoval, RemovalCommand, RemovalOutcome, RemovalsArgs,
};
use rmcp::{
    handler::server::{
        tool::{ToolRoute, ToolRouter},
        wrapper::Parameters,
    },
    model::{Tool, ToolAnnotations},
};
use sea_orm::{DatabaseTransaction, DbErr, TransactionTrait};
use serde_json::{Map, Value, json};
use std::{borrow::Cow, collections::HashSet, sync::Arc};

pub(in crate::features::watchlists::mcp) fn router() -> ToolRouter<WatchlistMcp> {
    let destructive = ToolAnnotations::new()
        .read_only(false)
        .destructive(true)
        .idempotent(false);
    ToolRouter::new()
        .with_route(ToolRoute::new(
            Tool::new(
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
            remove_watchlist_items,
        ))
        .with_route(ToolRoute::new(
            Tool::new(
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
            remove_watchlist_parents,
        ))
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

fn remove_watchlist_items(
    mcp: &WatchlistMcp,
    Parameters(args): Parameters<RemovalsArgs<ItemRemoval>>,
) -> BoxFuture<'_, StructuredEnvelope<BatchEnvelope<RemovalOutcome>>> {
    Box::pin(run_removals(
        &mcp.lists,
        "remove_watchlist_items",
        args,
        |transaction, command| {
            Box::pin(async move {
                let result =
                    remove_item_in(transaction, command.watchlist_id, command.item_id).await?;
                let touched = (result.removed_count > 0).then_some(command.watchlist_id);
                Ok((
                    RemovalOutcome::removed(
                        command.watchlist_id,
                        ConfirmedTarget::Item {
                            watchlist_item_id: command.item_id,
                        },
                        result.removed_count,
                        Cow::Borrowed(RemovalResult::item_message()),
                    ),
                    touched,
                ))
            })
        },
    ))
}

fn remove_watchlist_parents(
    mcp: &WatchlistMcp,
    Parameters(args): Parameters<RemovalsArgs<ParentRemoval>>,
) -> BoxFuture<'_, StructuredEnvelope<BatchEnvelope<RemovalOutcome>>> {
    Box::pin(run_removals(
        &mcp.lists,
        "remove_watchlist_parents",
        args,
        |transaction, command| {
            Box::pin(async move {
                let result =
                    remove_parent_in(transaction, command.watchlist_id, &command.parent_id).await?;
                let touched = (result.removed_count > 0).then_some(command.watchlist_id);
                Ok((
                    RemovalOutcome::removed(
                        command.watchlist_id,
                        ConfirmedTarget::Parent {
                            parent_id: command.parent_id,
                        },
                        result.removed_count,
                        Cow::Owned(result.parent_message()),
                    ),
                    touched,
                ))
            })
        },
    ))
}

async fn run_removals<Command, F>(
    lists: &Watchlists,
    tool_name: &str,
    args: RemovalsArgs<Command>,
    execute: F,
) -> StructuredEnvelope<BatchEnvelope<RemovalOutcome>>
where
    Command: RemovalCommand,
    F: for<'a> Fn(
        &'a DatabaseTransaction,
        Command,
    ) -> BoxFuture<'a, Result<(RemovalOutcome, Option<i64>), DbErr>>,
{
    let parsed = parse_removals(args);
    if !parsed.iter().any(|(_, entry)| entry.is_ok()) {
        return StructuredEnvelope(BatchEnvelope {
            results: fallback_results(parsed),
        });
    }
    let Ok(transaction) = lists.0.begin_with_options(immediate()).await else {
        return StructuredEnvelope(BatchEnvelope {
            results: fallback_results(parsed),
        });
    };
    let (mut results, touched) =
        execute_removals_in_transaction(&transaction, tool_name, parsed, execute).await;
    for watchlist_id in touched {
        if let Err(error) = bump_revision(&transaction, watchlist_id).await {
            eprintln!("MCP {tool_name} revision bump failed for watchlist {watchlist_id}: {error}");
        }
    }
    if let Err(error) = transaction.commit().await {
        eprintln!("MCP {tool_name} commit failed: {error}");
        for item in &mut results {
            item.outcome = RemovalOutcome::internal_error();
        }
    }
    StructuredEnvelope(BatchEnvelope { results })
}

fn parse_removals<Command: RemovalCommand>(
    args: RemovalsArgs<Command>,
) -> Vec<(usize, Result<Command, RemovalOutcome>)> {
    args.removals
        .into_iter()
        .enumerate()
        .map(|(index, input)| {
            let entry = match input.into_entry().map(Command::try_from) {
                None => Err(RemovalOutcome::internal_error()),
                Some(Err(validation_error)) => Err(validation_error),
                Some(Ok(command)) => Ok(command),
            };
            (index, entry)
        })
        .collect()
}

fn fallback_results<Command>(
    parsed: Vec<(usize, Result<Command, RemovalOutcome>)>,
) -> Vec<IndexedResult<RemovalOutcome>> {
    parsed
        .into_iter()
        .map(|(index, entry)| IndexedResult {
            index,
            outcome: entry.err().unwrap_or_else(RemovalOutcome::internal_error),
        })
        .collect()
}

async fn execute_removals_in_transaction<Command, F>(
    transaction: &DatabaseTransaction,
    tool_name: &str,
    parsed: Vec<(usize, Result<Command, RemovalOutcome>)>,
    execute: F,
) -> (Vec<IndexedResult<RemovalOutcome>>, HashSet<i64>)
where
    F: for<'a> Fn(
        &'a DatabaseTransaction,
        Command,
    ) -> BoxFuture<'a, Result<(RemovalOutcome, Option<i64>), DbErr>>,
{
    let mut touched = HashSet::new();
    let mut results = Vec::with_capacity(parsed.len());
    for (index, entry) in parsed {
        let outcome = match entry {
            Err(outcome) => outcome,
            Ok(command) => match execute(transaction, command).await {
                Ok((outcome, watchlist_id)) => {
                    if let Some(id) = watchlist_id {
                        touched.insert(id);
                    }
                    outcome
                }
                Err(error) => {
                    eprintln!("MCP {tool_name} database error at index {index}: {error}");
                    RemovalOutcome::internal_error()
                }
            },
        };
        results.push(IndexedResult { index, outcome });
    }
    (results, touched)
}
