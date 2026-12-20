use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{Map, Value, json};
use std::sync::Arc;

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

pub(super) fn obj(properties: Value, required: Option<Value>) -> Map<String, Value> {
    let mut schema = Map::from_iter([
        ("type".into(), "object".into()),
        ("properties".into(), properties),
    ]);
    if let Some(required) = required {
        schema.insert("required".into(), required);
    }
    schema
}

pub(super) fn req_obj(properties: Value) -> Value {
    let required: Vec<Value> = properties
        .as_object()
        .map(|map| map.keys().cloned().map(Value::String).collect())
        .unwrap_or_default();
    Value::Object(obj(properties, Some(Value::Array(required))))
}

pub(super) fn output(properties: Value, required: Option<Value>) -> Arc<Map<String, Value>> {
    Arc::new(obj(properties, required))
}

pub(super) fn batch_in(key: &str, items: Value) -> Map<String, Value> {
    let mut props = Map::new();
    props.insert(
        key.into(),
        json!({"type": "array", "minItems": 1, "items": items}),
    );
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
    let base = ToolAnnotations::new()
        .read_only(read_only)
        .destructive(destructive);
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
    Tool::new(name, description, input)
        .with_title(title)
        .with_annotations(annotations)
        .with_raw_output_schema(out)
}
