use crate::features::watchlists::{FieldPatch, ItemOrderMode};
use serde_json::{Map, Value};

pub(super) struct ShapeError;

#[derive(Clone, Copy)]
pub(super) enum PresentInteger {
    Absent,
    Value(i64),
    NotInteger,
}

pub(super) fn object(entry: &Value) -> Result<&Map<String, Value>, ShapeError> {
    entry.as_object().ok_or(ShapeError)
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

pub(super) fn present_integer(
    object: &Map<String, Value>,
    key: &str,
) -> Result<PresentInteger, ShapeError> {
    match object.get(key) {
        None => Ok(PresentInteger::Absent),
        Some(Value::Number(number)) => Ok(match number.as_i64() {
            Some(value) => PresentInteger::Value(value),
            None => PresentInteger::NotInteger,
        }),
        Some(_) => Err(ShapeError),
    }
}

pub(super) fn reorder_id(
    object: &Map<String, Value>,
    key: &str,
) -> Result<Option<i64>, ShapeError> {
    match object.get(key) {
        None => Ok(None),
        Some(value) => value.as_i64().map(Some).ok_or(ShapeError),
    }
}

pub(super) fn present_string<'a>(
    object: &'a Map<String, Value>,
    key: &str,
) -> Result<Option<&'a str>, ShapeError> {
    match object.get(key) {
        None => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        Some(_) => Err(ShapeError),
    }
}

pub(super) fn present_text<'a>(
    object: &'a Map<String, Value>,
    key: &str,
) -> Result<FieldPatch<&'a str>, ShapeError> {
    match object.get(key) {
        None => Ok(FieldPatch::Keep),
        Some(Value::Null) => Ok(FieldPatch::Clear),
        Some(Value::String(value)) => Ok(FieldPatch::Replace(value)),
        Some(_) => Err(ShapeError),
    }
}

pub(super) fn present_bool(
    object: &Map<String, Value>,
    key: &str,
) -> Result<Option<bool>, ShapeError> {
    match object.get(key) {
        None => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(ShapeError),
    }
}

pub(super) fn item_order_mode(
    object: &Map<String, Value>,
) -> Result<Option<ItemOrderMode>, ShapeError> {
    match object.get("itemOrderMode") {
        None => Ok(None),
        Some(Value::String(value)) => ItemOrderMode::parse(value).map(Some).ok_or(ShapeError),
        Some(_) => Err(ShapeError),
    }
}
