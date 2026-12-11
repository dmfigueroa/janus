//! Zod-compatible parsing for one `merge_watchlists` entry.
//!
//! v1 checks JSON types, then exactly one target, then the domain schema, and
//! reports only the first issue. A bad entry stays inside the batch.

use crate::features::watchlists::merge::{MergeInput, MergeInputTarget, MergeRequest};
use serde_json::Value;

const SOURCES_REQUIRED: &str = "At least one source watchlist must be selected";
const NAME_REQUIRED: &str = "Name is required";
const NOT_POSITIVE: &str = "Number must be greater than 0";
const NOT_INTEGER: &str = "Expected integer, received float";
const TARGET_REQUIRED: &str =
    "Provide either an existing target watchlist ID or a new target name.";

pub(super) fn parse_merge_entry(value: &Value) -> Result<MergeRequest, String> {
    let Some(object) = value.as_object() else {
        return Err(expected("object", value));
    };
    let sources = match object.get("sourceWatchlistIds") {
        None => Vec::new(),
        Some(sources) => number_array(sources)?,
    };
    let target_id = match object.get("targetWatchlistId") {
        None => None,
        Some(target_id) => Some(require_number(target_id)?),
    };
    let new_name = match object.get("newWatchlistName") {
        None => None,
        Some(new_name) => Some(require_string(new_name)?),
    };
    let target = match (target_id, new_name) {
        (Some(_), Some(_)) | (None, None) => return Err(TARGET_REQUIRED.to_owned()),
        (Some(target_id), None) => RawTarget::Existing(target_id),
        (None, Some(new_name)) => RawTarget::New(new_name),
    };
    if sources.is_empty() {
        return Err(SOURCES_REQUIRED.to_owned());
    }
    let source_watchlist_ids = sources
        .into_iter()
        .map(positive_int)
        .collect::<Result<Vec<_>, _>>()?;
    let target = match target {
        RawTarget::Existing(target_id) => MergeInputTarget::Existing(positive_int(target_id)?),
        RawTarget::New(new_name) => {
            if new_name.trim().is_empty() {
                return Err(NAME_REQUIRED.to_owned());
            }
            MergeInputTarget::New(new_name)
        }
    };
    MergeRequest::try_from(MergeInput {
        source_watchlist_ids,
        target,
    })
    .map_err(|rejection| rejection.message)
}

enum RawTarget {
    Existing(f64),
    New(String),
}

fn number_array(value: &Value) -> Result<Vec<f64>, String> {
    let Some(items) = value.as_array() else {
        return Err(expected("array", value));
    };
    items.iter().map(require_number).collect()
}

fn require_number(value: &Value) -> Result<f64, String> {
    value
        .as_f64()
        .filter(|number| number.is_finite())
        .ok_or_else(|| expected("number", value))
}

fn require_string(value: &Value) -> Result<String, String> {
    value
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| expected("string", value))
}

fn positive_int(number: f64) -> Result<i64, String> {
    if number.fract() != 0.0 || !(i64::MIN as f64..i64::MAX as f64).contains(&number) {
        return Err(NOT_INTEGER.to_owned());
    }
    let integer = number as i64;
    if integer <= 0 {
        return Err(NOT_POSITIVE.to_owned());
    }
    Ok(integer)
}

fn expected(kind: &str, value: &Value) -> String {
    format!("Expected {kind}, received {}", json_kind(value))
}

fn json_kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use super::parse_merge_entry;
    use serde_json::json;

    fn message(value: serde_json::Value) -> String {
        parse_merge_entry(&value).expect_err("entry should fail validation")
    }

    #[test]
    fn first_issue_matches_zod() {
        assert_eq!(message(json!(null)), "Expected object, received null");
        assert_eq!(
            message(json!({})),
            "Provide either an existing target watchlist ID or a new target name."
        );
        assert_eq!(
            message(json!({"sourceWatchlistIds": [1]})),
            "Provide either an existing target watchlist ID or a new target name."
        );
        assert_eq!(
            message(json!({"newWatchlistName": "  "})),
            "At least one source watchlist must be selected"
        );
        assert_eq!(
            message(json!({"sourceWatchlistIds": [1], "newWatchlistName": "   "})),
            "Name is required"
        );
        assert_eq!(
            message(json!({"sourceWatchlistIds": [], "newWatchlistName": "Name"})),
            "At least one source watchlist must be selected"
        );
        assert_eq!(
            message(json!({
                "sourceWatchlistIds": [1],
                "targetWatchlistId": 1,
                "newWatchlistName": "Invalid"
            })),
            "Provide either an existing target watchlist ID or a new target name."
        );
        assert_eq!(
            message(json!({"sourceWatchlistIds": [1], "targetWatchlistId": "invalid"})),
            "Expected number, received string"
        );
        assert_eq!(
            message(json!({"sourceWatchlistIds": [1.5], "targetWatchlistId": 1})),
            "Expected integer, received float"
        );
        assert_eq!(
            message(json!({"sourceWatchlistIds": [0], "targetWatchlistId": 1})),
            "Number must be greater than 0"
        );
        assert_eq!(
            message(json!({"sourceWatchlistIds": [0, 1.5], "targetWatchlistId": 1})),
            "Number must be greater than 0"
        );
        assert_eq!(
            message(json!({"sourceWatchlistIds": "nope", "newWatchlistName": "N"})),
            "Expected array, received string"
        );
        assert_eq!(
            message(json!({"sourceWatchlistIds": [1], "newWatchlistName": 5})),
            "Expected string, received number"
        );
        assert_eq!(
            message(json!({"sourceWatchlistIds": [1], "targetWatchlistId": null})),
            "Expected number, received null"
        );
        let request = parse_merge_entry(&json!({
            "sourceWatchlistIds": [2, 2, 3],
            "newWatchlistName": "  Merged Queue  "
        }))
        .expect("valid entry");
        assert_eq!(request.sources.len(), 3);
    }
}
