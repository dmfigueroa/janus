use super::McpCallError;
use crate::features::watchlists::addition::{InsertionIntent, InsertionPosition};
use crate::features::watchlists::{FieldPatch, ItemOrderMode};
use serde_json::{Map, Value};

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
        let number = value.as_f64()?;
        (number.is_finite()
            && number.fract() == 0.0
            && number >= i64::MIN as f64
            && number < i64::MAX as f64)
            .then_some(number as i64)
    })
}

pub(super) fn positive_integer(value: &Value) -> Option<i64> {
    json_integer(value).filter(|number| *number > 0)
}

pub(super) fn json_kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

pub(super) fn expected(kind: &str, value: &Value) -> String {
    format!("Expected {kind}, received {}", json_kind(value))
}

pub(super) fn zod_positive_int(value: &Value) -> Result<i64, String> {
    let Some(integer) = json_integer(value) else {
        return Err(match value {
            Value::Number(_) => "Expected integer, received float".into(),
            _ => expected("number", value),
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
        Some(value) => Some(
            value
                .as_i64()
                .filter(|id| *id > 0)
                .ok_or_else(|| invalid_message.to_owned())?,
        ),
    };
    let position = match entry.get(position_key) {
        None => None,
        Some(Value::Null) if allow_null => None,
        Some(Value::String(value)) => {
            Some(InsertionPosition::parse(value).ok_or_else(|| invalid_message.to_owned())?)
        }
        Some(_) => return Err(invalid_message.to_owned()),
    };
    match (
        position.is_some_and(InsertionPosition::is_anchor),
        reference,
    ) {
        (true, None) => Err(format!(
            "referenceItemId is required when {position_key} is before or after."
        )),
        (false, Some(_)) => Err(format!(
            "referenceItemId may only be set when {position_key} is before or after."
        )),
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

pub(super) fn present_integer(
    object: &Map<String, Value>,
    key: &str,
) -> Result<PresentInteger, ShapeError> {
    match object.get(key) {
        None => Ok(PresentInteger::Absent),
        Some(Value::Number(number)) => Ok(number
            .as_i64()
            .map_or(PresentInteger::NotInteger, PresentInteger::Value)),
        Some(_) => Err(ShapeError),
    }
}

pub(super) fn item_order_mode(
    object: &Map<String, Value>,
) -> Result<Option<ItemOrderMode>, ShapeError> {
    present(object, "itemOrderMode", |value| {
        value.as_str().and_then(ItemOrderMode::parse)
    })
}
