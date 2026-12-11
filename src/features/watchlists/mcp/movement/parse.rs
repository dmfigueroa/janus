use serde_json::Value;

use super::Target;
use crate::features::watchlists::{
    addition::{InsertionIntent, InsertionPosition},
    movement::MoveSource,
};

pub(super) fn command(
    entry: &Value,
    target: Target,
) -> Result<(MoveSource<'_>, i64, InsertionIntent), String> {
    let reference = reference_id(entry.get("referenceItemId"))?;
    let required = match target {
        Target::Item => "watchlistItemId and destinationWatchlistId are required.",
        Target::Parent => "watchlistId, parentId, and destinationWatchlistId are required.",
    };
    let destination = entry
        .get("destinationWatchlistId")
        .and_then(integer)
        .ok_or(required)?;
    let source = match target {
        Target::Item => MoveSource::Item {
            watchlist_id: None,
            item_id: entry
                .get("watchlistItemId")
                .and_then(integer)
                .ok_or(required)?,
        },
        Target::Parent => MoveSource::Parent {
            watchlist_id: entry.get("watchlistId").and_then(integer).ok_or(required)?,
            parent_id: entry
                .get("parentId")
                .and_then(Value::as_str)
                .ok_or(required)?,
        },
    };
    let position = entry
        .get("position")
        .map(|value| {
            value
                .as_str()
                .and_then(InsertionPosition::parse)
                .ok_or(required)
        })
        .transpose()?;
    match (
        position.is_some_and(InsertionPosition::is_anchor),
        reference,
    ) {
        (true, None) => {
            return Err("referenceItemId is required when position is before or after.".into());
        }
        (false, Some(_)) => {
            return Err("referenceItemId may only be set when position is before or after.".into());
        }
        _ => {}
    }
    Ok((
        source,
        destination,
        InsertionIntent {
            position,
            reference_item_id: reference,
        },
    ))
}

fn integer(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| {
        let value = value.as_f64()?;
        (value.fract() == 0.0 && value >= i64::MIN as f64 && value < i64::MAX as f64)
            .then_some(value as i64)
    })
}

fn reference_id(value: Option<&Value>) -> Result<Option<i64>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    let Some(reference) = integer(value) else {
        return Err(match value {
            Value::Number(_) => "Expected integer, received float".into(),
            _ => format!("Expected number, received {}", json_type(value)),
        });
    };
    if reference <= 0 {
        return Err("Number must be greater than 0".into());
    }
    Ok(Some(reference))
}

fn json_type(value: &Value) -> &'static str {
    match value {
        Value::Array(_) => "array",
        Value::Bool(_) => "boolean",
        Value::Null => "null",
        Value::Number(_) => "number",
        Value::Object(_) => "object",
        Value::String(_) => "string",
    }
}
