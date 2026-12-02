use crate::features::lineups::{Lineup, LineupReference, LineupRejection, SystemLineupKey};
use crate::features::watchlists::mcp::paged::summary_json;
use serde_json::{Map, Value, json};

const INTERNAL_ERROR_MESSAGE: &str =
    "The operation failed unexpectedly. Verify its state before retrying.";

pub fn list_envelope(lineups: &[Lineup]) -> Value {
    json!({
        "lineups": lineups.iter().map(lineup_json).collect::<Vec<_>>(),
    })
}

pub fn get_envelope(lineup: Option<&Lineup>) -> Value {
    match lineup {
        Some(lineup) => json!({
            "success": true,
            "lineup": lineup_json(lineup),
        }),
        None => json!({
            "success": false,
            "code": "not_found",
            "message": "Lineup not found.",
        }),
    }
}

pub fn batch_envelope(results: Vec<Value>) -> Value {
    json!({ "results": results })
}

pub fn batch_created_entry(index: usize, id: i64) -> Value {
    json!({
        "index": index,
        "success": true,
        "id": id,
        "code": "created",
        "message": "Lineup updated.",
    })
}

pub fn batch_success_entry(index: usize, code: &'static str) -> Value {
    json!({
        "index": index,
        "success": true,
        "code": code,
        "message": "Lineup updated.",
    })
}

pub fn batch_rejection_entry(index: usize, rejection: LineupRejection) -> Value {
    let mut entry = Map::new();
    entry.insert("index".into(), json!(index));
    entry.insert("success".into(), json!(false));
    entry.insert("code".into(), json!(rejection.code.as_str()));
    if let Some(field) = rejection.field {
        entry.insert("field".into(), json!(field.as_str()));
    }
    entry.insert("message".into(), json!(rejection.message));
    Value::Object(entry)
}

pub fn batch_invalid_entry(index: usize) -> Value {
    json!({
        "index": index,
        "success": false,
        "code": "validation_error",
        "message": "Invalid lineup input.",
    })
}

pub(super) fn batch_internal_error_entry(index: usize) -> Value {
    json!({
        "index": index,
        "success": false,
        "code": "internal_error",
        "message": INTERNAL_ERROR_MESSAGE,
    })
}

pub fn command_envelope(outcome: Result<(), LineupRejection>) -> Value {
    match outcome {
        Ok(()) => json!({ "success": true }),
        Err(rejection) => {
            let mut body = Map::new();
            body.insert("success".into(), json!(false));
            body.insert("code".into(), json!(rejection.code.as_str()));
            if let Some(field) = rejection.field {
                body.insert("field".into(), json!(field.as_str()));
            }
            body.insert("message".into(), json!(rejection.message));
            Value::Object(body)
        }
    }
}

pub(super) fn command_internal_error() -> Value {
    json!({
        "success": false,
        "code": "internal_error",
        "message": INTERNAL_ERROR_MESSAGE,
    })
}

fn lineup_json(lineup: &Lineup) -> Value {
    match lineup {
        Lineup::System(system) => json!({
            "id": system.identity.id,
            "name": system.identity.name,
            "enabled": system.identity.enabled,
            "rank": system.identity.rank,
            "kind": "system",
            "systemKey": system.system_key.as_str(),
            "reference": {
                "kind": "system",
                "key": system.system_key.as_str(),
            },
            "eligibleWatchlists": system.eligible_watchlists.iter().map(summary_json).collect::<Vec<_>>(),
            "eligibleCount": system.eligible_watchlists.len(),
        }),
        Lineup::Custom(custom) => json!({
            "id": custom.identity.id,
            "name": custom.identity.name,
            "enabled": custom.identity.enabled,
            "rank": custom.identity.rank,
            "kind": "custom",
            "systemKey": Value::Null,
            "reference": {
                "kind": "custom",
                "id": custom.identity.id,
            },
            "configuredWatchlists": custom.configured_watchlists.iter().map(summary_json).collect::<Vec<_>>(),
            "configuredCount": custom.configured_watchlists.len(),
            "eligibleWatchlists": custom.eligible_watchlists.iter().map(summary_json).collect::<Vec<_>>(),
            "eligibleCount": custom.eligible_watchlists.len(),
        }),
    }
}

pub(super) fn parse_reference_arg(
    arguments: &Map<String, Value>,
    tool_name: &str,
) -> Result<LineupReference, String> {
    let Some(reference) = arguments.get("reference") else {
        return Err(format!(
            "Invalid arguments for tool {tool_name}: reference is required."
        ));
    };
    parse_reference_value(reference)
        .ok_or_else(|| format!("Invalid arguments for tool {tool_name}: invalid lineup reference."))
}

pub(super) fn parse_reference_value(value: &Value) -> Option<LineupReference> {
    let reference = value.as_object()?;
    match reference.get("kind").and_then(Value::as_str)? {
        "system" => reference
            .get("key")
            .and_then(Value::as_str)
            .and_then(SystemLineupKey::parse)
            .map(LineupReference::System),
        "custom" => reference
            .get("id")
            .and_then(positive_json_integer)
            .map(LineupReference::Custom),
        _ => None,
    }
}

pub(super) fn positive_json_integer(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| {
                number.as_f64().and_then(|value| {
                    (value.is_finite()
                        && value.fract() == 0.0
                        && value > 0.0
                        && value < i64::MAX as f64)
                        .then_some(value as i64)
                })
            })
            .filter(|id| *id > 0),
        _ => None,
    }
}
