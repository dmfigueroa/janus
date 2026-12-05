use crate::features::watchlists::{
    ItemOrderMode,
    item_metadata::{FieldPatch, ItemTitle, PosterPath, ReleaseDate},
};
use serde_json::{Map, Value};

pub(super) struct ShapeError;

#[derive(Clone, Copy)]
pub(super) enum PresentInteger {
    Absent,
    Value(i64),
    NotInteger,
}

pub(super) enum PresentText<'a> {
    Absent,
    Clear,
    Value(&'a str),
}

pub(super) enum OptionalField<T> {
    Absent,
    Ready(T),
    Invalid(&'static str),
}

pub(super) fn object(entry: &Value) -> Result<&Map<String, Value>, ShapeError> {
    entry.as_object().ok_or(ShapeError)
}

pub(super) fn echoed_id(field: PresentInteger) -> Option<i64> {
    match field {
        PresentInteger::Value(id) => Some(id),
        PresentInteger::Absent | PresentInteger::NotInteger => None,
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
) -> Result<PresentText<'a>, ShapeError> {
    match object.get(key) {
        None => Ok(PresentText::Absent),
        Some(Value::Null) => Ok(PresentText::Clear),
        Some(Value::String(value)) => Ok(PresentText::Value(value)),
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

pub(super) fn optional_title(
    object: &Map<String, Value>,
) -> Result<OptionalField<ItemTitle>, ShapeError> {
    match present_string(object, "title")? {
        None => Ok(OptionalField::Absent),
        Some(value) => match ItemTitle::parse(value) {
            Ok(title) => Ok(OptionalField::Ready(title)),
            Err(error) => Ok(OptionalField::Invalid(error.message())),
        },
    }
}

pub(super) fn release_date_field(
    object: &Map<String, Value>,
) -> Result<OptionalField<FieldPatch<ReleaseDate>>, ShapeError> {
    match present_text(object, "releaseDate")? {
        PresentText::Absent => Ok(OptionalField::Ready(FieldPatch::Keep)),
        PresentText::Clear => Ok(OptionalField::Ready(FieldPatch::Clear)),
        PresentText::Value(value) => match ReleaseDate::parse(value) {
            Ok(date) => Ok(OptionalField::Ready(FieldPatch::Replace(date))),
            Err(error) => Ok(OptionalField::Invalid(error.message())),
        },
    }
}

pub(super) fn poster_field(
    object: &Map<String, Value>,
) -> Result<OptionalField<FieldPatch<PosterPath>>, ShapeError> {
    match present_text(object, "posterImage")? {
        PresentText::Absent => Ok(OptionalField::Ready(FieldPatch::Keep)),
        PresentText::Clear => Ok(OptionalField::Ready(FieldPatch::Clear)),
        PresentText::Value(value) => match PosterPath::parse(value) {
            Ok(path) => Ok(OptionalField::Ready(FieldPatch::Replace(path))),
            Err(error) => Ok(OptionalField::Invalid(error.message())),
        },
    }
}
