mod envelopes;
mod schema;

pub use envelopes::{
    batch_created_entry, batch_envelope, batch_invalid_entry, batch_rejection_entry,
    batch_success_entry, command_envelope, get_envelope, list_envelope,
};

use super::McpCallError;
use crate::features::lineups::{
    LineupChanges, LineupReference, create_custom_lineup, delete_lineup, read_lineup, read_lineups,
    reorder_lineups, set_lineup_watchlists, update_lineup,
};
use crate::features::watchlists::Watchlists;
use envelopes::{
    batch_internal_error_entry, command_internal_error, parse_reference_arg, parse_reference_value,
    positive_json_integer,
};
use rmcp::model::Tool;
use serde_json::{Map, Value};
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
            let reference = parse_reference_arg(&arguments, "get_lineup")
                .map_err(McpCallError::InvalidRequest)?;
            let lineup = read_lineup(lists, reference).await.map_err(|error| {
                eprintln!("MCP get_lineup database error: {error}");
                McpCallError::Failure("Unable to load lineup.".into())
            })?;
            Ok(get_envelope(lineup.as_ref()))
        }
        LineupOperation::Create => call_create_batch(lists, &arguments).await,
        LineupOperation::Update => call_update_batch(lists, &arguments).await,
        LineupOperation::Delete => call_delete_batch(lists, &arguments).await,
        LineupOperation::SetWatchlists => call_set_watchlists(lists, &arguments).await,
        LineupOperation::Reorder => call_reorder(lists, &arguments).await,
    }
}

async fn call_create_batch(
    lists: &Watchlists,
    arguments: &Map<String, Value>,
) -> Result<Value, McpCallError> {
    let entries = non_empty_array(
        arguments,
        "lineups",
        "Invalid arguments for tool create_lineups: lineups must be a non-empty array.",
    )?;
    let mut results = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let Some(name) = entry
            .as_object()
            .and_then(|object| object.get("name"))
            .and_then(Value::as_str)
        else {
            results.push(batch_invalid_entry(index));
            continue;
        };
        match create_custom_lineup(lists, name).await {
            Ok(Ok(id)) => results.push(batch_created_entry(index, id)),
            Ok(Err(rejection)) => results.push(batch_rejection_entry(index, rejection)),
            Err(error) => {
                eprintln!("MCP create_lineups database error at index {index}: {error}");
                results.push(batch_internal_error_entry(index));
            }
        }
    }
    Ok(batch_envelope(results))
}

async fn call_update_batch(
    lists: &Watchlists,
    arguments: &Map<String, Value>,
) -> Result<Value, McpCallError> {
    let entries = non_empty_array(
        arguments,
        "lineups",
        "Invalid arguments for tool update_lineups: lineups must be a non-empty array.",
    )?;
    let mut results = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let Some((reference, changes)) = parse_update_entry(entry) else {
            results.push(batch_invalid_entry(index));
            continue;
        };
        match update_lineup(lists, reference, changes).await {
            Ok(Ok(())) => results.push(batch_success_entry(index, "updated")),
            Ok(Err(rejection)) => results.push(batch_rejection_entry(index, rejection)),
            Err(error) => {
                eprintln!("MCP update_lineups database error at index {index}: {error}");
                results.push(batch_internal_error_entry(index));
            }
        }
    }
    Ok(batch_envelope(results))
}

async fn call_delete_batch(
    lists: &Watchlists,
    arguments: &Map<String, Value>,
) -> Result<Value, McpCallError> {
    let entries = non_empty_array(
        arguments,
        "lineups",
        "Invalid arguments for tool delete_lineups: lineups must be a non-empty array.",
    )?;
    let mut results = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let Some(reference) = parse_reference_value(entry) else {
            results.push(batch_invalid_entry(index));
            continue;
        };
        match delete_lineup(lists, reference).await {
            Ok(Ok(())) => results.push(batch_success_entry(index, "deleted")),
            Ok(Err(rejection)) => results.push(batch_rejection_entry(index, rejection)),
            Err(error) => {
                eprintln!("MCP delete_lineups database error at index {index}: {error}");
                results.push(batch_internal_error_entry(index));
            }
        }
    }
    Ok(batch_envelope(results))
}

async fn call_set_watchlists(
    lists: &Watchlists,
    arguments: &Map<String, Value>,
) -> Result<Value, McpCallError> {
    let reference = parse_reference_arg(arguments, "set_lineup_watchlists")
        .map_err(McpCallError::InvalidRequest)?;
    let Some(raw_ids) = arguments.get("watchlistIds").and_then(Value::as_array) else {
        return Err(McpCallError::InvalidRequest(
            "Invalid arguments for tool set_lineup_watchlists: watchlistIds must be an array."
                .into(),
        ));
    };
    let mut watchlist_ids = Vec::with_capacity(raw_ids.len());
    for raw_id in raw_ids {
        let Some(id) = positive_json_integer(raw_id) else {
            return Err(McpCallError::InvalidRequest(
                "Invalid arguments for tool set_lineup_watchlists: watchlistIds must contain positive integers."
                    .into(),
            ));
        };
        watchlist_ids.push(id);
    }
    match set_lineup_watchlists(lists, reference, &watchlist_ids).await {
        Ok(outcome) => Ok(command_envelope(outcome)),
        Err(error) => {
            eprintln!("MCP set_lineup_watchlists database error: {error}");
            Ok(command_internal_error())
        }
    }
}

async fn call_reorder(
    lists: &Watchlists,
    arguments: &Map<String, Value>,
) -> Result<Value, McpCallError> {
    let Some(raw_lineups) = arguments.get("lineups").and_then(Value::as_array) else {
        return Err(McpCallError::InvalidRequest(
            "Invalid arguments for tool reorder_lineups: lineups must be an array.".into(),
        ));
    };
    let mut references = Vec::with_capacity(raw_lineups.len());
    for raw_reference in raw_lineups {
        let Some(reference) = parse_reference_value(raw_reference) else {
            return Err(McpCallError::InvalidRequest(
                "Invalid arguments for tool reorder_lineups: invalid lineup reference.".into(),
            ));
        };
        references.push(reference);
    }
    match reorder_lineups(lists, &references).await {
        Ok(outcome) => Ok(command_envelope(outcome)),
        Err(error) => {
            eprintln!("MCP reorder_lineups database error: {error}");
            Ok(command_internal_error())
        }
    }
}

fn non_empty_array<'a>(
    arguments: &'a Map<String, Value>,
    key: &str,
    message: &str,
) -> Result<&'a [Value], McpCallError> {
    arguments
        .get(key)
        .and_then(Value::as_array)
        .filter(|entries| !entries.is_empty())
        .map(Vec::as_slice)
        .ok_or_else(|| McpCallError::InvalidRequest(message.into()))
}

fn parse_update_entry(entry: &Value) -> Option<(LineupReference, LineupChanges)> {
    let object = entry.as_object()?;
    let reference = parse_reference_value(object.get("reference")?)?;
    let name = match object.get("name") {
        None => None,
        Some(value) => Some(value.as_str()?.to_owned()),
    };
    let enabled = match object.get("enabled") {
        None => None,
        Some(value) => Some(value.as_bool()?),
    };
    Some((reference, LineupChanges { name, enabled }))
}
