use super::{Contract, LineupOperation};
use crate::features::lineups::SystemLineupKey;
use crate::features::watchlists::discovery::media_type_strings;
use crate::features::watchlists::mcp::paged::summary_schema;
use crate::features::watchlists::mcp::{object_schema, output_schema};
use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{Map, Value, json};
use std::sync::Arc;

const LIST_FIELDS: &[&str] = &[];
const GET_FIELDS: &[&str] = &["reference"];
const LINEUPS_FIELDS: &[&str] = &["lineups"];
const SET_WATCHLISTS_FIELDS: &[&str] = &["reference", "watchlistIds"];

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

pub(super) fn build_contracts() -> Vec<Contract> {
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
