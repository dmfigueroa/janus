//! MCP read contracts for automatic and custom lineups.

use super::paged::{summary_json, summary_schema};
use super::{McpCallError, object_schema, output_schema};
use crate::features::lineups::{
    Lineup, LineupReference, SystemLineupKey, read_lineup, read_lineups,
};
use crate::features::watchlists::{Watchlists, discovery::media_type_strings};
use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{Map, Value, json};
use std::sync::{Arc, LazyLock};

const LIST_FIELDS: &[&str] = &[];
const GET_FIELDS: &[&str] = &["reference"];

#[derive(Clone, Copy)]
enum LineupOperation {
    List,
    Get,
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
            let reference = parse_reference(&arguments).map_err(McpCallError::InvalidRequest)?;
            let lineup = read_lineup(lists, reference).await.map_err(|error| {
                eprintln!("MCP get_lineup database error: {error}");
                McpCallError::Failure("Unable to load lineup.".into())
            })?;
            Ok(get_envelope(lineup.as_ref()))
        }
    }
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

fn parse_reference(arguments: &Map<String, Value>) -> Result<LineupReference, String> {
    let Some(reference) = arguments.get("reference").and_then(Value::as_object) else {
        return Err("Invalid arguments for tool get_lineup: reference is required.".into());
    };
    match reference.get("kind").and_then(Value::as_str) {
        Some("system") => {
            let key = reference
                .get("key")
                .and_then(Value::as_str)
                .and_then(SystemLineupKey::parse)
                .ok_or_else(|| {
                    "Invalid arguments for tool get_lineup: invalid system lineup key.".to_owned()
                })?;
            Ok(LineupReference::System(key))
        }
        Some("custom") => {
            let id = reference
                .get("id")
                .and_then(positive_json_integer)
                .ok_or_else(|| {
                    "Invalid arguments for tool get_lineup: custom lineup id must be a positive integer."
                        .to_owned()
                })?;
            Ok(LineupReference::Custom(id))
        }
        _ => Err("Invalid arguments for tool get_lineup: invalid lineup reference kind.".into()),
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
    vec![
        read_contract(LineupContractSpec {
            name: "list_lineups",
            title: "List lineups",
            description: "List all lineups in configured order.",
            input_schema: Map::from_iter([
                ("type".into(), Value::from("object")),
                ("properties".into(), json!({})),
            ]),
            output_schema: list_output,
            accepted: LIST_FIELDS,
            operation: LineupOperation::List,
        }),
        read_contract(LineupContractSpec {
            name: "get_lineup",
            title: "Get lineup",
            description: "Read configured and eligible watchlists in a lineup.",
            input_schema: object_schema(
                json!({"reference": reference_schema()}),
                json!(["reference"]),
            ),
            output_schema: get_output,
            accepted: GET_FIELDS,
            operation: LineupOperation::Get,
        }),
    ]
}

struct LineupContractSpec {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    input_schema: Map<String, Value>,
    output_schema: Arc<Map<String, Value>>,
    accepted: &'static [&'static str],
    operation: LineupOperation,
}

fn read_contract(spec: LineupContractSpec) -> Contract {
    let mut tool = Tool::new(spec.name, spec.description, spec.input_schema);
    tool.title = Some(spec.title.into());
    tool.output_schema = Some(spec.output_schema);
    tool.annotations = Some(ToolAnnotations::new().read_only(true).destructive(false));
    Contract {
        name: spec.name,
        tool,
        accepted: spec.accepted,
        operation: spec.operation,
    }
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
