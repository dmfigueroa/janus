mod envelopes;
mod schema;

pub use envelopes::{
    batch_created_entry, batch_envelope, batch_invalid_entry, batch_rejection_entry,
    batch_success_entry, command_envelope, get_envelope, list_envelope,
};

use super::McpCallError;
use crate::features::lineups::{
    LineupChanges, LineupError, LineupReference, create_custom_lineup, delete_lineup, read_lineup,
    read_lineups, reorder_lineups, set_lineup_watchlists, update_lineup,
};
use crate::features::watchlists::Watchlists;
use envelopes::{
    McpLineupReference, PositiveId, batch_internal_error_entry, command_internal_error,
};
use rmcp::model::Tool;
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::{Map, Value};
use std::future::Future;
use std::sync::LazyLock;

#[derive(Clone, Copy)]
pub(super) enum LineupOperation {
    List,
    Get,
    Create,
    Update,
    Delete,
    SetWatchlists,
    Reorder,
}

pub struct Contract {
    pub name: &'static str,
    pub tool: Tool,
    pub accepted: &'static [&'static str],
    pub(super) operation: LineupOperation,
}

#[derive(Deserialize)]
struct CreateEntry {
    name: String,
}

#[derive(Deserialize)]
struct UpdateEntry {
    reference: McpLineupReference,
    #[serde(default, deserialize_with = "deserialize_present_string")]
    name: Option<String>,
    #[serde(default, deserialize_with = "deserialize_present_bool")]
    enabled: Option<bool>,
}

#[derive(Deserialize)]
struct ReferenceArgs {
    reference: McpLineupReference,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetWatchlistsArgs {
    reference: McpLineupReference,
    watchlist_ids: Vec<PositiveId>,
}

#[derive(Deserialize)]
struct ReorderArgs {
    lineups: Vec<McpLineupReference>,
}

fn deserialize_present_string<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}

fn deserialize_present_bool<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<bool>, D::Error> {
    bool::deserialize(deserializer).map(Some)
}

static CONTRACTS: LazyLock<Vec<Contract>> = LazyLock::new(schema::build_contracts);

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
    CONTRACTS.iter().find(|contract| contract.name == name)
}

pub fn contracts() -> &'static [Contract] {
    &CONTRACTS
}

pub(in crate::features::watchlists::mcp) async fn call(
    lists: &Watchlists,
    contract: &Contract,
    mut arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    arguments.retain(|key, _| contract.accepted.contains(&key.as_str()));
    match contract.operation {
        LineupOperation::List => {
            let lineups = read_lineups(lists).await.map_err(|error| {
                eprintln!("MCP list_lineups database error: {error}");
                McpCallError::Failure("Unable to load lineups.".into())
            })?;
            Ok(list_envelope(&lineups))
        }
        LineupOperation::Get => {
            let args: ReferenceArgs = parse_args(arguments, "get_lineup")?;
            let lineup = read_lineup(lists, args.reference.into())
                .await
                .map_err(|error| {
                    eprintln!("MCP get_lineup database error: {error}");
                    McpCallError::Failure("Unable to load lineup.".into())
                })?;
            Ok(get_envelope(lineup.as_ref()))
        }
        LineupOperation::Create => {
            run_batch(
                "create_lineups",
                &arguments,
                |index, entry: CreateEntry| async move {
                    create_custom_lineup(lists, &entry.name)
                        .await
                        .map(|id| batch_created_entry(index, id))
                },
            )
            .await
        }
        LineupOperation::Update => {
            run_batch(
                "update_lineups",
                &arguments,
                |index, entry: UpdateEntry| async move {
                    update_lineup(
                        lists,
                        entry.reference.into(),
                        LineupChanges {
                            name: entry.name,
                            enabled: entry.enabled,
                        },
                    )
                    .await
                    .map(|()| batch_success_entry(index, "updated"))
                },
            )
            .await
        }
        LineupOperation::Delete => {
            run_batch(
                "delete_lineups",
                &arguments,
                |index, entry: McpLineupReference| async move {
                    delete_lineup(lists, entry.into())
                        .await
                        .map(|()| batch_success_entry(index, "deleted"))
                },
            )
            .await
        }
        LineupOperation::SetWatchlists => {
            let args: SetWatchlistsArgs = parse_args(arguments, "set_lineup_watchlists")?;
            let watchlist_ids: Vec<i64> = args.watchlist_ids.into_iter().map(|id| id.0).collect();
            run_command(
                "set_lineup_watchlists",
                set_lineup_watchlists(lists, args.reference.into(), &watchlist_ids).await,
            )
        }
        LineupOperation::Reorder => {
            let args: ReorderArgs = parse_args(arguments, "reorder_lineups")?;
            let references: Vec<LineupReference> =
                args.lineups.into_iter().map(Into::into).collect();
            run_command("reorder_lineups", reorder_lineups(lists, &references).await)
        }
    }
}

fn parse_args<T: DeserializeOwned>(
    arguments: Map<String, Value>,
    tool_name: &str,
) -> Result<T, McpCallError> {
    serde_json::from_value(Value::Object(arguments)).map_err(|error| {
        McpCallError::InvalidRequest(format!("Invalid arguments for tool {tool_name}: {error}"))
    })
}

fn run_command(tool_name: &str, outcome: Result<(), LineupError>) -> Result<Value, McpCallError> {
    match outcome {
        Ok(()) => Ok(command_envelope(Ok(()))),
        Err(LineupError::Rejected(rejection)) => Ok(command_envelope(Err(rejection))),
        Err(LineupError::Database(error)) => {
            eprintln!("MCP {tool_name} database error: {error}");
            Ok(command_internal_error())
        }
    }
}

async fn run_batch<Entry, F, Fut>(
    tool_name: &str,
    arguments: &Map<String, Value>,
    run_entry: F,
) -> Result<Value, McpCallError>
where
    Entry: DeserializeOwned,
    F: Fn(usize, Entry) -> Fut,
    Fut: Future<Output = Result<Value, LineupError>>,
{
    let Some(entries) = arguments
        .get("lineups")
        .and_then(Value::as_array)
        .filter(|entries| !entries.is_empty())
    else {
        return Err(McpCallError::InvalidRequest(format!(
            "Invalid arguments for tool {tool_name}: lineups must be a non-empty array."
        )));
    };
    let mut results = Vec::with_capacity(entries.len());
    for (index, raw_entry) in entries.iter().enumerate() {
        let Ok(entry) = serde_json::from_value::<Entry>(raw_entry.clone()) else {
            results.push(batch_invalid_entry(index));
            continue;
        };
        match run_entry(index, entry).await {
            Ok(value) => results.push(value),
            Err(LineupError::Rejected(rejection)) => {
                results.push(batch_rejection_entry(index, rejection));
            }
            Err(LineupError::Database(error)) => {
                eprintln!("MCP {tool_name} database error at index {index}: {error}");
                results.push(batch_internal_error_entry(index));
            }
        }
    }
    Ok(batch_envelope(results))
}
