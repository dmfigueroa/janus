mod schema;

use super::McpCallError;
use super::batch::INTERNAL_ERROR_MESSAGE;
use super::paged::summary_json;
use super::parse::{non_empty_array, positive_integer};
use crate::features::lineups::{
    Lineup, LineupChanges, LineupError, LineupReference, LineupRejection, SystemLineupKey,
    create_custom_lineup, delete_lineup, read_lineup, read_lineups, reorder_lineups,
    set_lineup_watchlists, update_lineup,
};
use crate::features::watchlists::Watchlists;
use rmcp::model::Tool;
use serde_json::{Map, Value, json};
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

static CONTRACTS: LazyLock<Vec<Contract>> = LazyLock::new(schema::build_contracts);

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
        LineupOperation::List => read_lineups(lists)
            .await
            .map(|lineups| list_envelope(&lineups))
            .map_err(|error| {
                eprintln!("MCP list_lineups database error: {error}");
                McpCallError::Failure("Unable to load lineups.".into())
            }),
        LineupOperation::Get => {
            let reference = parse_reference(arguments.get("reference"), "get_lineup")?;
            read_lineup(lists, reference)
                .await
                .map(|lineup| get_envelope(lineup.as_ref()))
                .map_err(|error| {
                    eprintln!("MCP get_lineup database error: {error}");
                    McpCallError::Failure("Unable to load lineup.".into())
                })
        }
        LineupOperation::Create => {
            run_batch("create_lineups", &arguments, |index, entry| async move {
                let name = entry
                    .as_object()
                    .and_then(|map| map.get("name"))
                    .and_then(Value::as_str);
                let Some(name) = name else {
                    return Ok(batch_invalid_entry(index));
                };
                create_custom_lineup(lists, name)
                    .await
                    .map(|id| batch_created_entry(index, id))
            })
            .await
        }
        LineupOperation::Update => {
            run_batch("update_lineups", &arguments, |index, entry| async move {
                let Some((reference, changes)) = parse_update(entry) else {
                    return Ok(batch_invalid_entry(index));
                };
                update_lineup(lists, reference, changes)
                    .await
                    .map(|()| batch_success_entry(index, "updated"))
            })
            .await
        }
        LineupOperation::Delete => {
            run_batch("delete_lineups", &arguments, |index, entry| async move {
                let Some(reference) = parse_ref_value(entry) else {
                    return Ok(batch_invalid_entry(index));
                };
                delete_lineup(lists, reference)
                    .await
                    .map(|()| batch_success_entry(index, "deleted"))
            })
            .await
        }
        LineupOperation::SetWatchlists => {
            let reference = parse_reference(arguments.get("reference"), "set_lineup_watchlists")?;
            let ids = arguments
                .get("watchlistIds")
                .and_then(Value::as_array)
                .and_then(|items| items.iter().map(positive_integer).collect::<Option<Vec<_>>>())
                .ok_or_else(|| McpCallError::InvalidRequest("Invalid arguments for tool set_lineup_watchlists: watchlistIds must be positive integers.".into()))?;
            Ok(run_command(
                "set_lineup_watchlists",
                set_lineup_watchlists(lists, reference, &ids).await,
            ))
        }
        LineupOperation::Reorder => {
            let references = arguments
                .get("lineups")
                .and_then(Value::as_array)
                .and_then(|items| {
                    items
                        .iter()
                        .map(parse_ref_value)
                        .collect::<Option<Vec<_>>>()
                })
                .ok_or_else(|| {
                    McpCallError::InvalidRequest(
                        "Invalid arguments for tool reorder_lineups: invalid lineup references."
                            .into(),
                    )
                })?;
            Ok(run_command(
                "reorder_lineups",
                reorder_lineups(lists, &references).await,
            ))
        }
    }
}

fn parse_ref_value(value: &Value) -> Option<LineupReference> {
    let map = value.as_object()?;
    match map.get("kind")?.as_str()? {
        "system" => SystemLineupKey::parse(map.get("key")?.as_str()?).map(LineupReference::System),
        "custom" => positive_integer(map.get("id")?).map(LineupReference::Custom),
        _ => None,
    }
}

fn parse_reference(
    value: Option<&Value>,
    tool_name: &str,
) -> Result<LineupReference, McpCallError> {
    value.and_then(parse_ref_value).ok_or_else(|| {
        McpCallError::InvalidRequest(format!(
            "Invalid arguments for tool {tool_name}: invalid reference."
        ))
    })
}

fn parse_update(value: &Value) -> Option<(LineupReference, LineupChanges)> {
    let map = value.as_object()?;
    let reference = parse_ref_value(map.get("reference")?)?;
    let name = match map.get("name") {
        None => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return None,
    };
    let enabled = match map.get("enabled") {
        None => None,
        Some(Value::Bool(flag)) => Some(*flag),
        Some(_) => return None,
    };
    Some((reference, LineupChanges { name, enabled }))
}

fn run_command(tool_name: &str, outcome: Result<(), LineupError>) -> Value {
    match outcome {
        Ok(()) => command_envelope(Ok(())),
        Err(LineupError::Rejected(rejection)) => command_envelope(Err(rejection)),
        Err(LineupError::Database(error)) => {
            eprintln!("MCP {tool_name} database error: {error}");
            json!({ "success": false, "code": "internal_error", "message": INTERNAL_ERROR_MESSAGE })
        }
    }
}

async fn run_batch<'a, F, Fut>(
    tool_name: &str,
    arguments: &'a Map<String, Value>,
    run_entry: F,
) -> Result<Value, McpCallError>
where
    F: Fn(usize, &'a Value) -> Fut,
    Fut: Future<Output = Result<Value, LineupError>>,
{
    let entries = non_empty_array(
        arguments,
        "lineups",
        format!("Invalid arguments for tool {tool_name}: lineups must be a non-empty array."),
    )?;
    let mut results = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let value = match run_entry(index, entry).await {
            Ok(value) => value,
            Err(LineupError::Rejected(rejection)) => batch_rejection_entry(index, rejection),
            Err(LineupError::Database(error)) => {
                eprintln!("MCP {tool_name} database error at index {index}: {error}");
                json!({ "index": index, "success": false, "code": "internal_error", "message": INTERNAL_ERROR_MESSAGE })
            }
        };
        results.push(value);
    }
    Ok(batch_envelope(results))
}

pub fn list_envelope(lineups: &[Lineup]) -> Value {
    json!({ "lineups": lineups.iter().map(lineup_json).collect::<Vec<_>>() })
}

pub fn get_envelope(lineup: Option<&Lineup>) -> Value {
    match lineup {
        Some(lineup) => json!({ "success": true, "lineup": lineup_json(lineup) }),
        None => json!({ "success": false, "code": "not_found", "message": "Lineup not found." }),
    }
}

pub fn batch_envelope(results: Vec<Value>) -> Value {
    json!({ "results": results })
}

pub fn batch_created_entry(index: usize, id: i64) -> Value {
    json!({ "index": index, "success": true, "id": id, "code": "created", "message": "Lineup updated." })
}

pub fn batch_success_entry(index: usize, code: &'static str) -> Value {
    json!({ "index": index, "success": true, "code": code, "message": "Lineup updated." })
}

fn rejection_json(rejection: LineupRejection, index: Option<usize>) -> Value {
    let mut value =
        json!({ "success": false, "code": rejection.code, "message": rejection.message });
    if let Some(index) = index {
        value["index"] = json!(index);
    }
    if let Some(field) = rejection.field {
        value["field"] = json!(field);
    }
    value
}

pub fn batch_rejection_entry(index: usize, rejection: LineupRejection) -> Value {
    rejection_json(rejection, Some(index))
}

pub fn batch_invalid_entry(index: usize) -> Value {
    json!({ "index": index, "success": false, "code": "validation_error", "message": "Invalid lineup input." })
}

pub fn command_envelope(outcome: Result<(), LineupRejection>) -> Value {
    match outcome {
        Ok(()) => json!({ "success": true }),
        Err(rejection) => rejection_json(rejection, None),
    }
}

fn lineup_json(lineup: &Lineup) -> Value {
    let (identity, eligible, kind, system_key, reference, configured) = match lineup {
        Lineup::System(system) => (
            &system.identity,
            &system.eligible_watchlists,
            "system",
            json!(system.system_key),
            json!({ "kind": "system", "key": system.system_key }),
            None,
        ),
        Lineup::Custom(custom) => (
            &custom.identity,
            &custom.eligible_watchlists,
            "custom",
            Value::Null,
            json!({ "kind": "custom", "id": custom.identity.id }),
            Some(&custom.configured_watchlists),
        ),
    };
    let mut value = json!({
        "id": identity.id, "name": identity.name, "enabled": identity.enabled,
        "rank": identity.rank, "kind": kind, "systemKey": system_key, "reference": reference,
        "eligibleWatchlists": eligible.iter().map(summary_json).collect::<Vec<_>>(),
        "eligibleCount": eligible.len(),
    });
    if let Some(configured) = configured {
        value["configuredWatchlists"] =
            json!(configured.iter().map(summary_json).collect::<Vec<_>>());
        value["configuredCount"] = json!(configured.len());
    }
    value
}
