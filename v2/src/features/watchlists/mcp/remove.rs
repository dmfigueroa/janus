use super::{McpCallError, object_schema, output_schema};
use crate::features::watchlists::{RemovalResult, Watchlists};
use rmcp::model::{Tool, ToolAnnotations};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::sync::{Arc, LazyLock};

const ACCEPTED_FIELDS: &[&str] = &["removals"];
const INTERNAL_ERROR_MESSAGE: &str =
    "The operation failed unexpectedly. Verify its state before retrying.";

#[derive(Clone, Copy)]
enum RemoveOperation {
    Items,
    Parents,
}

pub struct Contract {
    pub name: &'static str,
    pub tool: Tool,
    pub accepted: &'static [&'static str],
    operation: RemoveOperation,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct RawRemovalEntry {
    watchlist_id: Option<Value>,
    watchlist_item_id: Option<Value>,
    parent_id: Option<Value>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RemovalBatchEntry {
    index: usize,
    success: bool,
    code: &'static str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    watchlist_id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    watchlist_item_id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    affected_count: Option<u64>,
}

#[derive(Serialize)]
struct BatchEnvelope {
    results: Vec<RemovalBatchEntry>,
}

impl RemovalBatchEntry {
    fn internal_error(index: usize) -> Self {
        Self {
            index,
            success: false,
            code: "internal_error",
            message: INTERNAL_ERROR_MESSAGE.to_owned(),
            watchlist_id: None,
            watchlist_item_id: None,
            parent_id: None,
            affected_count: None,
        }
    }
}

static CONTRACTS: LazyLock<Vec<Contract>> = LazyLock::new(build_contracts);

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

fn build_contracts() -> Vec<Contract> {
    let destructive = ToolAnnotations::new()
        .read_only(false)
        .destructive(true)
        .idempotent(false);
    vec![
        build_contract(
            "remove_watchlist_items",
            "Remove watchlist items",
            "Remove one or more individual watchlist items from a watchlist by their stable internal Janus watchlist item ID. Each removal targets a single item within an explicit watchlist and never removes sibling items or every item belonging to a parent; it is processed independently and returns an ordered result. This is irreversible; removed items cannot be restored. To remove every item of a series or other parent, use remove_watchlist_parents instead.",
            removals_input_schema(json!({
                "watchlistId": { "type": "integer" },
                "watchlistItemId": { "type": "integer" },
            })),
            removals_output_schema("watchlistItemId", "number"),
            destructive.clone(),
            RemoveOperation::Items,
        ),
        build_contract(
            "remove_watchlist_parents",
            "Remove whole watchlist parent groups",
            "Remove every watchlist item belonging to one or more parents, such as all episodes of a TV series, from an explicit watchlist. Each removal targets a watchlist and parent identity and is processed independently, returning an ordered result that reports the parent and the number of items removed. This is irreversible and removes all items of the selected parent; it is distinct from remove_watchlist_items, which removes a single item at a time.",
            removals_input_schema(json!({
                "watchlistId": { "type": "integer" },
                "parentId": { "type": "string" },
            })),
            removals_output_schema("parentId", "string"),
            destructive,
            RemoveOperation::Parents,
        ),
    ]
}

fn build_contract(
    name: &'static str,
    title: &'static str,
    description: &'static str,
    input_schema: Map<String, Value>,
    output_schema: Arc<Map<String, Value>>,
    annotations: ToolAnnotations,
    operation: RemoveOperation,
) -> Contract {
    let mut tool = Tool::new(name, description, input_schema)
        .with_title(title)
        .with_annotations(annotations);
    tool.output_schema = Some(output_schema);
    Contract {
        name,
        tool,
        accepted: ACCEPTED_FIELDS,
        operation,
    }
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
    mut arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    arguments.retain(|key, _| contract.accepted.contains(&key.as_str()));
    let Some(entries) = arguments
        .get("removals")
        .and_then(Value::as_array)
        .filter(|entries| !entries.is_empty())
    else {
        return Err(McpCallError::InvalidRequest(format!(
            "Invalid arguments for tool {}: removals must be a non-empty array.",
            contract.name
        )));
    };
    let mut results = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let outcome = match contract.operation {
            RemoveOperation::Items => remove_item_entry(lists, index, entry).await,
            RemoveOperation::Parents => remove_parent_entry(lists, index, entry).await,
        };
        results.push(outcome);
    }
    serde_json::to_value(BatchEnvelope { results })
        .map_err(|error| McpCallError::Failure(error.to_string()))
}

fn parse_raw_entry(raw: &Value) -> RawRemovalEntry {
    serde_json::from_value(raw.clone()).unwrap_or_default()
}

async fn remove_item_entry(lists: &Watchlists, index: usize, raw: &Value) -> RemovalBatchEntry {
    if raw.is_null() {
        return RemovalBatchEntry::internal_error(index);
    }
    let parsed = parse_raw_entry(raw);
    let (Some(watchlist_id), Some(item_id)) = (
        parsed.watchlist_id.as_ref().and_then(exact_i64),
        parsed.watchlist_item_id.as_ref().and_then(exact_i64),
    ) else {
        return RemovalBatchEntry {
            index,
            success: false,
            code: "validation_error",
            message: "watchlistId and watchlistItemId are required.".into(),
            watchlist_id: echoed_number(parsed.watchlist_id.as_ref()),
            watchlist_item_id: echoed_number(parsed.watchlist_item_id.as_ref()),
            parent_id: None,
            affected_count: Some(0),
        };
    };
    match lists.remove_item(watchlist_id, item_id).await {
        Ok(result) => RemovalBatchEntry {
            index,
            success: true,
            code: "removed",
            message: RemovalResult::item_message().into(),
            watchlist_id: Some(Value::from(watchlist_id)),
            watchlist_item_id: Some(Value::from(item_id)),
            parent_id: None,
            affected_count: Some(result.removed_count),
        },
        Err(error) => {
            eprintln!("MCP remove_watchlist_items database error at index {index}: {error}");
            RemovalBatchEntry::internal_error(index)
        }
    }
}

async fn remove_parent_entry(lists: &Watchlists, index: usize, raw: &Value) -> RemovalBatchEntry {
    if raw.is_null() {
        return RemovalBatchEntry::internal_error(index);
    }
    let parsed = parse_raw_entry(raw);
    let (Some(watchlist_id), Some(parent_id)) = (
        parsed.watchlist_id.as_ref().and_then(exact_i64),
        parsed.parent_id.as_ref().and_then(Value::as_str),
    ) else {
        return RemovalBatchEntry {
            index,
            success: false,
            code: "validation_error",
            message: "watchlistId and parentId are required.".into(),
            watchlist_id: echoed_number(parsed.watchlist_id.as_ref()),
            watchlist_item_id: None,
            parent_id: parsed
                .parent_id
                .as_ref()
                .and_then(Value::as_str)
                .map(str::to_owned),
            affected_count: Some(0),
        };
    };
    match lists.remove_parent(watchlist_id, parent_id).await {
        Ok(result) => RemovalBatchEntry {
            index,
            success: true,
            code: "removed",
            message: result.parent_message(),
            watchlist_id: Some(Value::from(watchlist_id)),
            watchlist_item_id: None,
            parent_id: Some(parent_id.to_owned()),
            affected_count: Some(result.removed_count),
        },
        Err(error) => {
            eprintln!("MCP remove_watchlist_parents database error at index {index}: {error}");
            RemovalBatchEntry::internal_error(index)
        }
    }
}

fn echoed_number(value: Option<&Value>) -> Option<Value> {
    let Value::Number(number) = value? else {
        return None;
    };
    Some(
        exact_i64_from_number(number)
            .map(Value::from)
            .unwrap_or_else(|| Value::Number(number.clone())),
    )
}

fn exact_i64(value: &Value) -> Option<i64> {
    value.as_number().and_then(exact_i64_from_number)
}

fn exact_i64_from_number(number: &serde_json::Number) -> Option<i64> {
    number
        .as_i64()
        .or_else(|| number.as_u64().and_then(|value| i64::try_from(value).ok()))
        .or_else(|| {
            number
                .as_f64()
                .filter(|&float| {
                    float.is_finite()
                        && float.fract() == 0.0
                        && float >= i64::MIN as f64
                        && float < i64::MAX as f64
                })
                .map(|float| float as i64)
        })
}
