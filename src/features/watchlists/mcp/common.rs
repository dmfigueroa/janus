use super::McpCallError;
use crate::features::watchlists::{
    FieldPatch, ItemOrderMode, Watchlists,
    addition::{InsertionIntent, InsertionPosition},
    storage::{bump_revision, immediate},
};
use crate::integrations::provider::BoxFuture;
use rmcp::model::{Tool, ToolAnnotations};
use sea_orm::{DatabaseTransaction, TransactionTrait};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::{collections::HashSet, sync::Arc};

pub(super) const INTERNAL_ERROR_MESSAGE: &str = "The operation failed unexpectedly. Verify its state before retrying.";

#[derive(Serialize)]
pub(super) struct BatchEnvelope<T> {
    pub(super) results: Vec<IndexedResult<T>>,
}
#[derive(Serialize)]
pub(super) struct IndexedResult<T> {
    pub(super) index: usize,
    #[serde(flatten)]
    pub(super) outcome: T,
}

pub(super) fn batch_row(index: usize, success: bool, code: &str, message: impl Serialize) -> Value {
    json!({"index": index, "success": success, "code": code, "message": message})
}
pub(super) fn internal_row(index: usize) -> Value {
    batch_row(index, false, "internal_error", INTERNAL_ERROR_MESSAGE)
}

pub(super) async fn run_transactional_batch<Item, Outcome, F>(
    lists: &Watchlists,
    label: &str,
    items: Vec<Result<Item, Outcome>>,
    mut execute: F,
    mut make_internal_error: impl FnMut(usize) -> Outcome,
    mut on_commit_failure: impl FnMut(usize, &mut Outcome),
) -> Vec<Outcome>
where
    F: for<'a> FnMut(&'a DatabaseTransaction, usize, Item, &'a mut HashSet<i64>) -> BoxFuture<'a, Outcome>,
{
    let fallback = |entries: Vec<Result<Item, Outcome>>, error_fn: &mut dyn FnMut(usize) -> Outcome| {
        entries.into_iter().enumerate().map(|(index, entry)| entry.err().unwrap_or_else(|| error_fn(index))).collect()
    };
    if !items.iter().any(Result::is_ok) {
        return fallback(items, &mut make_internal_error);
    }
    let transaction = match lists.0.begin_with_options(immediate()).await {
        Ok(transaction) => transaction,
        Err(error) => {
            eprintln!("MCP {label} transaction begin failed: {error}");
            return fallback(items, &mut make_internal_error);
        }
    };
    let (mut touched, mut results) = (HashSet::new(), Vec::with_capacity(items.len()));
    for (index, item) in items.into_iter().enumerate() {
        results.push(match item {
            Err(rejected) => rejected,
            Ok(command) => execute(&transaction, index, command, &mut touched).await,
        });
    }
    for watchlist_id in touched {
        if let Err(error) = bump_revision(&transaction, watchlist_id).await {
            eprintln!("MCP {label} revision bump failed for watchlist {watchlist_id}: {error}");
        }
    }
    if let Err(error) = transaction.commit().await {
        eprintln!("MCP {label} commit failed: {error}");
        for (index, outcome) in results.iter_mut().enumerate() {
            on_commit_failure(index, outcome);
        }
    }
    results
}

pub(super) fn s() -> Value {
    json!({"type": "string"})
}
pub(super) fn ns() -> Value {
    json!({"type": ["string", "null"]})
}
pub(super) fn n() -> Value {
    json!({"type": "number"})
}
pub(super) fn nn() -> Value {
    json!({"type": ["number", "null"]})
}
pub(super) fn b() -> Value {
    json!({"type": "boolean"})
}
pub(super) fn int() -> Value {
    json!({"type": "integer"})
}
pub(super) fn pos() -> Value {
    json!({"type": "integer", "minimum": 1})
}
pub(super) fn arr(items: Value) -> Value {
    json!({"type": "array", "items": items})
}
pub(super) fn enm(values: &[&str]) -> Value {
    json!({"type": "string", "enum": values})
}
pub(super) fn desc(mut schema: Value, text: &str) -> Value {
    schema["description"] = json!(text);
    schema
}
pub(super) fn obj(properties: Value, required: Option<Value>) -> Map<String, Value> {
    let mut schema = Map::from_iter([("type".into(), "object".into()), ("properties".into(), properties)]);
    if let Some(required) = required {
        schema.insert("required".into(), required);
    }
    schema
}
pub(super) fn req_obj(properties: Value) -> Value {
    let required: Vec<Value> =
        properties.as_object().map(|map| map.keys().cloned().map(Value::String).collect()).unwrap_or_default();
    Value::Object(obj(properties, Some(Value::Array(required))))
}
pub(super) fn output(properties: Value, required: Option<Value>) -> Arc<Map<String, Value>> {
    Arc::new(obj(properties, required))
}
pub(super) fn batch_in(key: &str, items: Value) -> Map<String, Value> {
    let mut props = Map::new();
    props.insert(key.into(), json!({"type": "array", "minItems": 1, "items": items}));
    obj(Value::Object(props), Some(json!([key])))
}
pub(super) fn batch_out(extra: &[(&str, Value)]) -> Arc<Map<String, Value>> {
    let mut props = Map::from_iter([
        ("index".into(), json!({"type": "integer", "minimum": 0})),
        ("success".into(), b()),
        ("code".into(), s()),
        ("message".into(), s()),
    ]);
    for (key, value) in extra {
        props.insert((*key).into(), value.clone());
    }
    output(
        json!({"results": arr(json!({"type": "object", "properties": props, "required": ["index", "success", "code", "message"]}))}),
        Some(json!(["results"])),
    )
}
pub(super) fn ann(read_only: bool, destructive: bool, idempotent: Option<bool>) -> ToolAnnotations {
    let base = ToolAnnotations::new().read_only(read_only).destructive(destructive);
    idempotent.map_or(base.clone(), |value| base.idempotent(value))
}
pub(super) fn build_tool(
    name: &'static str,
    title: &'static str,
    description: &'static str,
    input: Map<String, Value>,
    out: Arc<Map<String, Value>>,
    annotations: ToolAnnotations,
) -> Tool {
    Tool::new(name, description, input).with_title(title).with_annotations(annotations).with_raw_output_schema(out)
}

pub(super) struct ShapeError;
#[derive(Clone, Copy)]
pub(super) enum PresentInteger {
    Absent,
    Value(i64),
    NotInteger,
}
impl PresentInteger {
    pub(super) fn required(self) -> Result<i64, &'static str> {
        match self {
            Self::Value(id) => Ok(id),
            Self::Absent => Err("Required"),
            Self::NotInteger => Err("Expected integer, received number"),
        }
    }
}
pub(super) fn json_integer(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| {
        let num = value.as_f64()?;
        (num.is_finite() && num.fract() == 0.0 && num >= i64::MIN as f64 && num < i64::MAX as f64).then_some(num as i64)
    })
}
pub(super) fn positive_integer(value: &Value) -> Option<i64> {
    json_integer(value).filter(|number| *number > 0)
}
pub(super) fn expected(kind: &str, value: &Value) -> String {
    let actual = match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    };
    format!("Expected {kind}, received {actual}")
}
pub(super) fn zod_positive_int(value: &Value) -> Result<i64, String> {
    let Some(integer) = json_integer(value) else {
        return Err(if value.is_number() {
            "Expected integer, received float".into()
        } else {
            expected("number", value)
        });
    };
    if integer <= 0 {
        return Err("Number must be greater than 0".into());
    }
    Ok(integer)
}
pub(super) fn non_empty_array<'a>(
    arguments: &'a Map<String, Value>,
    key: &str,
    message: impl Into<String>,
) -> Result<&'a [Value], McpCallError> {
    arguments
        .get(key)
        .and_then(Value::as_array)
        .filter(|entries| !entries.is_empty())
        .map(Vec::as_slice)
        .ok_or_else(|| McpCallError::InvalidRequest(message.into()))
}
pub(super) fn parse_insertion(
    entry: &Map<String, Value>,
    position_key: &str,
    allow_null: bool,
    invalid_message: &str,
    zod_reference: bool,
) -> Result<Option<InsertionIntent>, String> {
    let reference = match entry.get("referenceItemId") {
        None => None,
        Some(Value::Null) if allow_null => None,
        Some(value) if zod_reference => Some(zod_positive_int(value)?),
        Some(value) => Some(value.as_i64().filter(|id| *id > 0).ok_or_else(|| invalid_message.to_owned())?),
    };
    let position = match entry.get(position_key) {
        None => None,
        Some(Value::Null) if allow_null => None,
        Some(Value::String(value)) => Some(InsertionPosition::parse(value).ok_or_else(|| invalid_message.to_owned())?),
        Some(_) => return Err(invalid_message.to_owned()),
    };
    match (position.is_some_and(InsertionPosition::is_anchor), reference) {
        (true, None) => Err(format!("referenceItemId is required when {position_key} is before or after.")),
        (false, Some(_)) => Err(format!("referenceItemId may only be set when {position_key} is before or after.")),
        _ => InsertionIntent::from_parts(position, reference).map_err(str::to_owned),
    }
}
pub(super) fn present<'a, T>(
    object: &'a Map<String, Value>,
    key: &str,
    parse: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<Option<T>, ShapeError> {
    match object.get(key) {
        None => Ok(None),
        Some(value) => parse(value).map(Some).ok_or(ShapeError),
    }
}
pub(super) fn field_patch<'a, T>(
    object: &'a Map<String, Value>,
    key: &str,
    parse: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<FieldPatch<T>, ShapeError> {
    match object.get(key) {
        None => Ok(FieldPatch::Keep),
        Some(Value::Null) => Ok(FieldPatch::Clear),
        Some(value) => parse(value).map(FieldPatch::Replace).ok_or(ShapeError),
    }
}
pub(super) fn present_integer(object: &Map<String, Value>, key: &str) -> Result<PresentInteger, ShapeError> {
    match object.get(key) {
        None => Ok(PresentInteger::Absent),
        Some(Value::Number(number)) => Ok(number.as_i64().map_or(PresentInteger::NotInteger, PresentInteger::Value)),
        Some(_) => Err(ShapeError),
    }
}
pub(super) fn item_order_mode(object: &Map<String, Value>) -> Result<Option<ItemOrderMode>, ShapeError> {
    present(object, "itemOrderMode", |value| value.as_str().and_then(ItemOrderMode::parse))
}
