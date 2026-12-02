use super::paged::{summary_json, summary_schema};
use super::{McpCallError, object_schema, output_schema};
use crate::features::lineups::{
    Lineup, LineupChanges, LineupReference, LineupRejection, SystemLineupKey, create_custom_lineup,
    delete_lineup, read_lineup, read_lineups, reorder_lineups, set_lineup_watchlists,
    update_lineup,
};
use crate::features::watchlists::{Watchlists, discovery::media_type_strings};
use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{Map, Value, json};
use std::sync::{Arc, LazyLock};

const LIST_FIELDS: &[&str] = &[];
const GET_FIELDS: &[&str] = &["reference"];
const LINEUPS_FIELDS: &[&str] = &["lineups"];
const SET_WATCHLISTS_FIELDS: &[&str] = &["reference", "watchlistIds"];
const INTERNAL_ERROR_MESSAGE: &str =
    "The operation failed unexpectedly. Verify its state before retrying.";

#[derive(Clone, Copy)]
enum LineupOperation {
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
    operation: LineupOperation,
}

static CONTRACTS: LazyLock<Vec<Contract>> = LazyLock::new(build_contracts);

pub(super) fn tools() -> Vec<Tool> {
    CONTRACTS
        .iter()
        .map(|contract| contract.tool.clone())
        .collect()
}

pub(super) fn tool(name: &str) -> Option<Tool> {
    contract(name).map(|contract| contract.tool.clone())
}

pub fn contract(name: &str) -> Option<&'static Contract> {
    CONTRACTS.iter().find(|contract| contract.name == name)
}

pub fn contracts() -> &'static [Contract] {
    &CONTRACTS
}

pub(super) async fn call(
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

pub fn list_envelope(lineups: &[Lineup]) -> Value {
    json!({
        "lineups": lineups.iter().map(lineup_json).collect::<Vec<_>>(),
    })
}

pub fn get_envelope(lineup: Option<&Lineup>) -> Value {
    match lineup {
        Some(lineup) => json!({
            "success": true,
            "lineup": lineup_json(lineup),
        }),
        None => json!({
            "success": false,
            "code": "not_found",
            "message": "Lineup not found.",
        }),
    }
}

pub fn batch_envelope(results: Vec<Value>) -> Value {
    json!({ "results": results })
}

pub fn batch_created_entry(index: usize, id: i64) -> Value {
    json!({
        "index": index,
        "success": true,
        "id": id,
        "code": "created",
        "message": "Lineup updated.",
    })
}

pub fn batch_success_entry(index: usize, code: &'static str) -> Value {
    json!({
        "index": index,
        "success": true,
        "code": code,
        "message": "Lineup updated.",
    })
}

pub fn batch_rejection_entry(index: usize, rejection: LineupRejection) -> Value {
    let mut entry = Map::new();
    entry.insert("index".into(), json!(index));
    entry.insert("success".into(), json!(false));
    entry.insert("code".into(), json!(rejection.code.as_str()));
    if let Some(field) = rejection.field {
        entry.insert("field".into(), json!(field.as_str()));
    }
    entry.insert("message".into(), json!(rejection.message));
    Value::Object(entry)
}

pub fn batch_invalid_entry(index: usize) -> Value {
    json!({
        "index": index,
        "success": false,
        "code": "validation_error",
        "message": "Invalid lineup input.",
    })
}

fn batch_internal_error_entry(index: usize) -> Value {
    json!({
        "index": index,
        "success": false,
        "code": "internal_error",
        "message": INTERNAL_ERROR_MESSAGE,
    })
}

pub fn command_envelope(outcome: Result<(), LineupRejection>) -> Value {
    match outcome {
        Ok(()) => json!({ "success": true }),
        Err(rejection) => {
            let mut body = Map::new();
            body.insert("success".into(), json!(false));
            body.insert("code".into(), json!(rejection.code.as_str()));
            if let Some(field) = rejection.field {
                body.insert("field".into(), json!(field.as_str()));
            }
            body.insert("message".into(), json!(rejection.message));
            Value::Object(body)
        }
    }
}

fn command_internal_error() -> Value {
    json!({
        "success": false,
        "code": "internal_error",
        "message": INTERNAL_ERROR_MESSAGE,
    })
}

fn lineup_json(lineup: &Lineup) -> Value {
    match lineup {
        Lineup::System(system) => json!({
            "id": system.identity.id,
            "name": system.identity.name,
            "enabled": system.identity.enabled,
            "rank": system.identity.rank,
            "kind": "system",
            "systemKey": system.system_key.as_str(),
            "reference": {
                "kind": "system",
                "key": system.system_key.as_str(),
            },
            "eligibleWatchlists": system.eligible_watchlists.iter().map(summary_json).collect::<Vec<_>>(),
            "eligibleCount": system.eligible_watchlists.len(),
        }),
        Lineup::Custom(custom) => json!({
            "id": custom.identity.id,
            "name": custom.identity.name,
            "enabled": custom.identity.enabled,
            "rank": custom.identity.rank,
            "kind": "custom",
            "systemKey": Value::Null,
            "reference": {
                "kind": "custom",
                "id": custom.identity.id,
            },
            "configuredWatchlists": custom.configured_watchlists.iter().map(summary_json).collect::<Vec<_>>(),
            "configuredCount": custom.configured_watchlists.len(),
            "eligibleWatchlists": custom.eligible_watchlists.iter().map(summary_json).collect::<Vec<_>>(),
            "eligibleCount": custom.eligible_watchlists.len(),
        }),
    }
}

fn parse_reference_arg(
    arguments: &Map<String, Value>,
    tool_name: &str,
) -> Result<LineupReference, String> {
    let Some(reference) = arguments.get("reference") else {
        return Err(format!(
            "Invalid arguments for tool {tool_name}: reference is required."
        ));
    };
    parse_reference_value(reference)
        .ok_or_else(|| format!("Invalid arguments for tool {tool_name}: invalid lineup reference."))
}

fn parse_reference_value(value: &Value) -> Option<LineupReference> {
    let reference = value.as_object()?;
    match reference.get("kind").and_then(Value::as_str)? {
        "system" => reference
            .get("key")
            .and_then(Value::as_str)
            .and_then(SystemLineupKey::parse)
            .map(LineupReference::System),
        "custom" => reference
            .get("id")
            .and_then(positive_json_integer)
            .map(LineupReference::Custom),
        _ => None,
    }
}

fn positive_json_integer(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| {
                number.as_f64().and_then(|value| {
                    (value.is_finite()
                        && value.fract() == 0.0
                        && value > 0.0
                        && value < i64::MAX as f64)
                        .then_some(value as i64)
                })
            })
            .filter(|id| *id > 0),
        _ => None,
    }
}

fn build_contracts() -> Vec<Contract> {
    let media = json!({"type": "string", "enum": media_type_strings()});
    let lineup = lineup_schema(&media);
    let list_output = output_schema(
        json!({"lineups": {"type": "array", "items": lineup}}),
        Some(json!(["lineups"])),
    );
    let get_output = output_schema(
        json!({
            "success": {"type": "boolean"},
            "lineup": lineup,
            "code": {"type": "string"},
            "message": {"type": "string"},
        }),
        Some(json!(["success"])),
    );
    let batch_output = batch_output_schema();
    let command_output = command_output_schema();
    let reference = reference_schema();

    vec![
        contract_entry(LineupContractSpec {
            name: "list_lineups",
            title: "List lineups",
            description: "List all lineups in configured order.",
            input_schema: Map::from_iter([
                ("type".into(), Value::from("object")),
                ("properties".into(), json!({})),
            ]),
            output_schema: list_output,
            annotations: ToolAnnotations::new().read_only(true).destructive(false),
            accepted: LIST_FIELDS,
            operation: LineupOperation::List,
        }),
        contract_entry(LineupContractSpec {
            name: "get_lineup",
            title: "Get lineup",
            description: "Read configured and eligible watchlists in a lineup.",
            input_schema: object_schema(json!({"reference": reference}), json!(["reference"])),
            output_schema: get_output,
            annotations: ToolAnnotations::new().read_only(true).destructive(false),
            accepted: GET_FIELDS,
            operation: LineupOperation::Get,
        }),
        contract_entry(LineupContractSpec {
            name: "create_lineups",
            title: "Create lineups",
            description: "Create custom lineups in order.",
            input_schema: object_schema(
                json!({
                    "lineups": {
                        "type": "array",
                        "minItems": 1,
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": {"type": "string"},
                            },
                            "required": ["name"],
                        },
                    },
                }),
                json!(["lineups"]),
            ),
            output_schema: batch_output.clone(),
            annotations: ToolAnnotations::new().read_only(false).destructive(false),
            accepted: LINEUPS_FIELDS,
            operation: LineupOperation::Create,
        }),
        contract_entry(LineupContractSpec {
            name: "update_lineups",
            title: "Update lineups",
            description: "Rename or enable lineups.",
            input_schema: object_schema(
                json!({
                    "lineups": {
                        "type": "array",
                        "minItems": 1,
                        "items": {
                            "type": "object",
                            "properties": {
                                "reference": reference_schema(),
                                "name": {"type": "string"},
                                "enabled": {"type": "boolean"},
                            },
                            "required": ["reference"],
                        },
                    },
                }),
                json!(["lineups"]),
            ),
            output_schema: batch_output.clone(),
            annotations: ToolAnnotations::new().read_only(false).destructive(false),
            accepted: LINEUPS_FIELDS,
            operation: LineupOperation::Update,
        }),
        contract_entry(LineupContractSpec {
            name: "delete_lineups",
            title: "Delete lineups",
            description: "Delete custom lineups without deleting watchlists.",
            input_schema: object_schema(
                json!({
                    "lineups": {
                        "type": "array",
                        "minItems": 1,
                        "items": reference_schema(),
                    },
                }),
                json!(["lineups"]),
            ),
            output_schema: batch_output,
            annotations: ToolAnnotations::new().read_only(false).destructive(true),
            accepted: LINEUPS_FIELDS,
            operation: LineupOperation::Delete,
        }),
        contract_entry(LineupContractSpec {
            name: "set_lineup_watchlists",
            title: "Set lineup watchlists",
            description: "Replace all configured watchlists in a custom lineup.",
            input_schema: object_schema(
                json!({
                    "reference": reference_schema(),
                    "watchlistIds": {
                        "type": "array",
                        "items": {"type": "integer", "minimum": 1},
                    },
                }),
                json!(["reference", "watchlistIds"]),
            ),
            output_schema: command_output.clone(),
            annotations: ToolAnnotations::new()
                .read_only(false)
                .destructive(true)
                .idempotent(true),
            accepted: SET_WATCHLISTS_FIELDS,
            operation: LineupOperation::SetWatchlists,
        }),
        contract_entry(LineupContractSpec {
            name: "reorder_lineups",
            title: "Reorder lineups",
            description: "Replace the complete order of all lineups.",
            input_schema: object_schema(
                json!({
                    "lineups": {
                        "type": "array",
                        "items": reference_schema(),
                    },
                }),
                json!(["lineups"]),
            ),
            output_schema: command_output,
            annotations: ToolAnnotations::new()
                .read_only(false)
                .destructive(false)
                .idempotent(true),
            accepted: LINEUPS_FIELDS,
            operation: LineupOperation::Reorder,
        }),
    ]
}

struct LineupContractSpec {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    input_schema: Map<String, Value>,
    output_schema: Arc<Map<String, Value>>,
    annotations: ToolAnnotations,
    accepted: &'static [&'static str],
    operation: LineupOperation,
}

fn contract_entry(spec: LineupContractSpec) -> Contract {
    let mut tool = Tool::new(spec.name, spec.description, spec.input_schema);
    tool.title = Some(spec.title.into());
    tool.output_schema = Some(spec.output_schema);
    tool.annotations = Some(spec.annotations);
    Contract {
        name: spec.name,
        tool,
        accepted: spec.accepted,
        operation: spec.operation,
    }
}

fn batch_output_schema() -> Arc<Map<String, Value>> {
    let result = json!({
        "type": "object",
        "properties": {
            "index": {"type": "integer", "minimum": 0},
            "success": {"type": "boolean"},
            "code": {"type": "string"},
            "message": {"type": "string"},
            "id": {"type": "number"},
            "field": {"type": "string"},
        },
        "required": ["index", "success", "code", "message"],
    });
    output_schema(
        json!({"results": {"type": "array", "items": result}}),
        Some(json!(["results"])),
    )
}

fn command_output_schema() -> Arc<Map<String, Value>> {
    output_schema(
        json!({
            "success": {"type": "boolean"},
            "code": {"type": "string"},
            "message": {"type": "string"},
            "field": {"type": "string"},
        }),
        Some(json!(["success"])),
    )
}

fn reference_schema() -> Value {
    json!({
        "anyOf": [
            {
                "type": "object",
                "properties": {
                    "kind": {"type": "string", "const": "system"},
                    "key": {"type": "string", "enum": SystemLineupKey::all_as_str()},
                },
                "required": ["kind", "key"],
            },
            {
                "type": "object",
                "properties": {
                    "kind": {"type": "string", "const": "custom"},
                    "id": {"type": "integer", "minimum": 1},
                },
                "required": ["kind", "id"],
            },
        ]
    })
}

fn lineup_schema(media: &Value) -> Value {
    let summaries = json!({"type": "array", "items": summary_schema(media)});
    let reference = reference_schema();
    json!({
        "anyOf": [
            {
                "type": "object",
                "properties": {
                    "id": {"type": "number"},
                    "name": {"type": "string"},
                    "enabled": {"type": "boolean"},
                    "rank": {"type": "number"},
                    "kind": {"type": "string", "const": "system"},
                    "systemKey": {"type": "string", "enum": SystemLineupKey::all_as_str()},
                    "reference": reference,
                    "eligibleWatchlists": summaries,
                    "eligibleCount": {"type": "number"},
                },
                "required": [
                    "id",
                    "name",
                    "enabled",
                    "rank",
                    "kind",
                    "systemKey",
                    "reference",
                    "eligibleWatchlists",
                    "eligibleCount",
                ],
            },
            {
                "type": "object",
                "properties": {
                    "id": {"type": "number"},
                    "name": {"type": "string"},
                    "enabled": {"type": "boolean"},
                    "rank": {"type": "number"},
                    "kind": {"type": "string", "const": "custom"},
                    "systemKey": {"type": "null"},
                    "reference": reference,
                    "configuredWatchlists": summaries,
                    "configuredCount": {"type": "number"},
                    "eligibleWatchlists": summaries,
                    "eligibleCount": {"type": "number"},
                },
                "required": [
                    "id",
                    "name",
                    "enabled",
                    "rank",
                    "kind",
                    "systemKey",
                    "reference",
                    "configuredWatchlists",
                    "configuredCount",
                    "eligibleWatchlists",
                    "eligibleCount",
                ],
            },
        ]
    })
}
