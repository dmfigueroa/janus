use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{Map, Value, json};
use std::sync::Arc;

pub(super) fn obj(properties: Value, required: Option<Value>) -> Map<String, Value> {
    let mut schema = Map::from_iter([
        ("type".into(), Value::from("object")),
        ("properties".into(), properties),
    ]);
    if let Some(required) = required {
        schema.insert("required".into(), required);
    }
    schema
}

pub(super) fn obj_all_required(properties: Value) -> Value {
    let required: Vec<Value> = properties
        .as_object()
        .map(|map| map.keys().cloned().map(Value::String).collect())
        .unwrap_or_default();
    Value::Object(obj(properties, Some(Value::Array(required))))
}

pub(super) fn output(properties: Value, required: Option<Value>) -> Arc<Map<String, Value>> {
    Arc::new(obj(properties, required))
}

pub(super) fn batch_input(key: &str, items: Value) -> Map<String, Value> {
    let mut properties = Map::new();
    properties.insert(
        key.into(),
        json!({ "type": "array", "minItems": 1, "items": items }),
    );
    obj(Value::Object(properties), Some(json!([key])))
}

pub(super) fn batch_output(extra: &[(&str, Value)]) -> Arc<Map<String, Value>> {
    let mut properties = Map::from_iter([
        ("index".into(), json!({ "type": "integer", "minimum": 0 })),
        ("success".into(), json!({ "type": "boolean" })),
        ("code".into(), json!({ "type": "string" })),
        ("message".into(), json!({ "type": "string" })),
    ]);
    for (key, value) in extra {
        properties.insert((*key).into(), value.clone());
    }
    output(
        json!({
            "results": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": properties,
                    "required": ["index", "success", "code", "message"],
                }
            }
        }),
        Some(json!(["results"])),
    )
}

pub(super) fn annotations(
    read_only: bool,
    destructive: bool,
    idempotent: Option<bool>,
) -> ToolAnnotations {
    let annotations = ToolAnnotations::new()
        .read_only(read_only)
        .destructive(destructive);
    match idempotent {
        Some(value) => annotations.idempotent(value),
        None => annotations,
    }
}

pub(super) fn build_tool(
    name: &'static str,
    title: &'static str,
    description: &'static str,
    input_schema: Map<String, Value>,
    output_schema: Arc<Map<String, Value>>,
    annotations: ToolAnnotations,
) -> Tool {
    Tool::new(name, description, input_schema)
        .with_title(title)
        .with_annotations(annotations)
        .with_raw_output_schema(output_schema)
}
