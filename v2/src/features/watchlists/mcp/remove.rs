use super::{McpCallError, object_schema, output_schema};
use crate::features::watchlists::{RemovalResult, Watchlists};
use rmcp::model::{Tool, ToolAnnotations};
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
                "items": {
                    "type": "object",
                    "properties": item_properties,
                },
            }
        }),
        json!(["removals"]),
    )
}

fn removals_output_schema(target_key: &str, target_type: &str) -> Arc<Map<String, Value>> {
    let mut properties = Map::from_iter([
        ("index".into(), json!({ "type": "integer", "minimum": 0 })),
        ("success".into(), json!({ "type": "boolean" })),
        ("code".into(), json!({ "type": "string" })),
        ("message".into(), json!({ "type": "string" })),
        ("watchlistId".into(), json!({ "type": "number" })),
        ("affectedCount".into(), json!({ "type": "number" })),
    ]);
    properties.insert(target_key.into(), json!({ "type": target_type }));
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
        let result = match contract.operation {
            RemoveOperation::Items => remove_item_entry(lists, index, entry).await,
            RemoveOperation::Parents => remove_parent_entry(lists, index, entry).await,
        };
        results.push(result);
    }
    Ok(json!({ "results": results }))
}

async fn remove_item_entry(lists: &Watchlists, index: usize, raw: &Value) -> Value {
    if raw.is_null() {
        return internal_error_entry(index);
    }
    let object = raw.as_object();
    let raw_watchlist_id = object.and_then(|map| map.get("watchlistId"));
    let raw_item_id = object.and_then(|map| map.get("watchlistItemId"));
    let (Some(watchlist_id), Some(item_id)) = (
        raw_watchlist_id.and_then(exact_i64),
        raw_item_id.and_then(exact_i64),
    ) else {
        return invalid_item_entry(index, raw_watchlist_id, raw_item_id);
    };
    match lists.remove_item(watchlist_id, item_id).await {
        Ok(result) => json!({
            "index": index,
            "success": true,
            "code": "removed",
            "message": RemovalResult::item_message(),
            "watchlistId": watchlist_id,
            "watchlistItemId": item_id,
            "affectedCount": result.removed_count,
        }),
        Err(error) => {
            eprintln!("MCP remove_watchlist_items database error at index {index}: {error}");
            internal_error_entry(index)
        }
    }
}

async fn remove_parent_entry(lists: &Watchlists, index: usize, raw: &Value) -> Value {
    if raw.is_null() {
        return internal_error_entry(index);
    }
    let object = raw.as_object();
    let raw_watchlist_id = object.and_then(|map| map.get("watchlistId"));
    let raw_parent_id = object.and_then(|map| map.get("parentId"));
    let (Some(watchlist_id), Some(parent_id)) = (
        raw_watchlist_id.and_then(exact_i64),
        raw_parent_id.and_then(Value::as_str),
    ) else {
        return invalid_parent_entry(index, raw_watchlist_id, raw_parent_id);
    };
    match lists.remove_parent(watchlist_id, parent_id).await {
        Ok(result) => json!({
            "index": index,
            "success": true,
            "code": "removed",
            "message": result.parent_message(),
            "watchlistId": watchlist_id,
            "parentId": parent_id,
            "affectedCount": result.removed_count,
        }),
        Err(error) => {
            eprintln!("MCP remove_watchlist_parents database error at index {index}: {error}");
            internal_error_entry(index)
        }
    }
}

fn invalid_item_entry(
    index: usize,
    raw_watchlist_id: Option<&Value>,
    raw_item_id: Option<&Value>,
) -> Value {
    let mut entry = base_validation_entry(index, "watchlistId and watchlistItemId are required.");
    echo_number(&mut entry, "watchlistId", raw_watchlist_id);
    echo_number(&mut entry, "watchlistItemId", raw_item_id);
    Value::Object(entry)
}

fn invalid_parent_entry(
    index: usize,
    raw_watchlist_id: Option<&Value>,
    raw_parent_id: Option<&Value>,
) -> Value {
    let mut entry = base_validation_entry(index, "watchlistId and parentId are required.");
    echo_number(&mut entry, "watchlistId", raw_watchlist_id);
    if let Some(parent_id) = raw_parent_id.and_then(Value::as_str) {
        entry.insert("parentId".into(), Value::String(parent_id.to_owned()));
    }
    Value::Object(entry)
}

fn base_validation_entry(index: usize, message: &'static str) -> Map<String, Value> {
    Map::from_iter([
        ("index".into(), json!(index)),
        ("success".into(), Value::Bool(false)),
        ("code".into(), Value::String("validation_error".into())),
        ("message".into(), Value::String(message.into())),
        ("affectedCount".into(), json!(0)),
    ])
}

fn internal_error_entry(index: usize) -> Value {
    json!({
        "index": index,
        "success": false,
        "code": "internal_error",
        "message": INTERNAL_ERROR_MESSAGE,
    })
}

fn echo_number(entry: &mut Map<String, Value>, key: &str, value: Option<&Value>) {
    let Some(Value::Number(number)) = value else {
        return;
    };
    let echoed = exact_i64_from_number(number)
        .map(Value::from)
        .unwrap_or_else(|| Value::Number(number.clone()));
    entry.insert(key.into(), echoed);
}

fn exact_i64(value: &Value) -> Option<i64> {
    value.as_number().and_then(exact_i64_from_number)
}

fn exact_i64_from_number(number: &serde_json::Number) -> Option<i64> {
    if let Some(integer) = number.as_i64() {
        return Some(integer);
    }
    if let Some(unsigned) = number.as_u64() {
        return i64::try_from(unsigned).ok();
    }
    let float = number.as_f64()?;
    if float.is_finite()
        && float.fract() == 0.0
        && float >= i64::MIN as f64
        && float < i64::MAX as f64
    {
        return Some(float as i64);
    }
    None
}
