use super::McpCallError;
use super::parse::{expected, non_empty_array, zod_positive_int};
use super::schema::{annotations, batch_input, batch_output, build_tool};
use crate::features::watchlists::Watchlists;
use crate::features::watchlists::merge::{
    MergeInput, MergeInputTarget, MergeOutcome, MergeRequest,
};
use rmcp::model::Tool;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

const TARGET_REQUIRED: &str =
    "Provide either an existing target watchlist ID or a new target name.";
const MERGE_INTERNAL_ERROR: &str = "The merge failed. No changes were made for this operation.";

static TOOL: LazyLock<Tool> = LazyLock::new(|| {
    build_tool(
        "merge_watchlists",
        "Merge watchlists",
        "Merge explicit source watchlists into an existing target or a newly named target. Non-target source watchlists are permanently deleted. Each merge is atomic and processed independently in order; failures leave that merge unchanged. Do not retry a successful merge because its sources no longer exist.",
        batch_input(
            "merges",
            json!({
                "type": "object",
                "properties": {
                    "sourceWatchlistIds": { "type": "array", "items": { "type": "number" } },
                    "targetWatchlistId": { "type": "number" },
                    "newWatchlistName": { "type": "string" }
                }
            }),
        ),
        batch_output(&[
            ("targetWatchlistId", json!({ "type": "number" })),
            (
                "deletedSourceWatchlistIds",
                json!({ "type": "array", "items": { "type": "number" } }),
            ),
        ]),
        annotations(false, true, Some(false)),
    )
});

pub(super) fn tool() -> &'static Tool {
    &TOOL
}

pub(super) async fn call(
    lists: &Watchlists,
    arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    let merges = non_empty_array(
        &arguments,
        "merges",
        "Array must contain at least 1 element(s)",
    )?;
    let mut results = Vec::with_capacity(merges.len());
    for (index, entry) in merges.iter().enumerate() {
        let row = match parse_merge_entry(entry) {
            Err(message) => {
                json!({ "index": index, "success": false, "code": "validation_error", "message": message })
            }
            Ok(request) => match lists.merge(request).await {
                Ok(MergeOutcome::Merged {
                    target_id,
                    deleted_source_ids,
                }) => json!({
                    "index": index,
                    "success": true,
                    "code": "merged",
                    "message": "Watchlists merged.",
                    "targetWatchlistId": target_id,
                    "deletedSourceWatchlistIds": deleted_source_ids,
                }),
                Ok(MergeOutcome::Rejected(rejection)) => json!({
                    "index": index,
                    "success": false,
                    "code": if rejection.code.as_str() == "not_found" { "not_found" } else { "validation_error" },
                    "message": rejection.message,
                }),
                Err(error) => {
                    eprintln!("MCP merge_watchlists database error at index {index}: {error}");
                    json!({ "index": index, "success": false, "code": "internal_error", "message": MERGE_INTERNAL_ERROR })
                }
            },
        };
        results.push(row);
    }
    Ok(json!({ "results": results }))
}

fn parse_merge_entry(value: &Value) -> Result<MergeRequest, String> {
    let object = value.as_object().ok_or_else(|| expected("object", value))?;
    let sources: Vec<&Value> = match object.get("sourceWatchlistIds") {
        None => Vec::new(),
        Some(raw) => {
            let items = raw.as_array().ok_or_else(|| expected("array", raw))?;
            for item in items {
                item.as_f64()
                    .filter(|number| number.is_finite())
                    .ok_or_else(|| expected("number", item))?;
            }
            items.iter().collect()
        }
    };
    let target_raw = object
        .get("targetWatchlistId")
        .map(|raw| {
            raw.as_f64()
                .filter(|number| number.is_finite())
                .map(|_| raw)
                .ok_or_else(|| expected("number", raw))
        })
        .transpose()?;
    let new_name = object
        .get("newWatchlistName")
        .map(|raw| {
            raw.as_str()
                .map(str::to_owned)
                .ok_or_else(|| expected("string", raw))
        })
        .transpose()?;
    let target = match (target_raw, new_name) {
        (Some(_), Some(_)) | (None, None) => return Err(TARGET_REQUIRED.to_owned()),
        (Some(raw), None) => Ok(raw),
        (None, Some(name)) => Err(name),
    };
    if sources.is_empty() {
        return Err("At least one source watchlist must be selected".to_owned());
    }
    let source_watchlist_ids = sources
        .into_iter()
        .map(zod_positive_int)
        .collect::<Result<Vec<_>, _>>()?;
    let target = match target {
        Ok(raw) => MergeInputTarget::Existing(zod_positive_int(raw)?),
        Err(name) if name.trim().is_empty() => return Err("Name is required".to_owned()),
        Err(name) => MergeInputTarget::New(name),
    };
    MergeRequest::try_from(MergeInput {
        source_watchlist_ids,
        target,
    })
    .map_err(|rejection| rejection.message)
}

#[cfg(test)]
mod tests {
    use super::parse_merge_entry;
    use serde_json::json;

    #[test]
    fn first_issue_matches_zod() {
        let cases = [
            (json!(null), "Expected object, received null"),
            (
                json!({}),
                "Provide either an existing target watchlist ID or a new target name.",
            ),
            (
                json!({"sourceWatchlistIds": [1]}),
                "Provide either an existing target watchlist ID or a new target name.",
            ),
            (
                json!({"newWatchlistName": "  "}),
                "At least one source watchlist must be selected",
            ),
            (
                json!({"sourceWatchlistIds": [1], "newWatchlistName": "   "}),
                "Name is required",
            ),
            (
                json!({"sourceWatchlistIds": [], "newWatchlistName": "Name"}),
                "At least one source watchlist must be selected",
            ),
            (
                json!({"sourceWatchlistIds": [1], "targetWatchlistId": 1, "newWatchlistName": "Invalid"}),
                "Provide either an existing target watchlist ID or a new target name.",
            ),
            (
                json!({"sourceWatchlistIds": [1], "targetWatchlistId": "invalid"}),
                "Expected number, received string",
            ),
            (
                json!({"sourceWatchlistIds": [1.5], "targetWatchlistId": 1}),
                "Expected integer, received float",
            ),
            (
                json!({"sourceWatchlistIds": [0], "targetWatchlistId": 1}),
                "Number must be greater than 0",
            ),
            (
                json!({"sourceWatchlistIds": [0, 1.5], "targetWatchlistId": 1}),
                "Number must be greater than 0",
            ),
            (
                json!({"sourceWatchlistIds": "nope", "newWatchlistName": "N"}),
                "Expected array, received string",
            ),
            (
                json!({"sourceWatchlistIds": [1], "newWatchlistName": 5}),
                "Expected string, received number",
            ),
            (
                json!({"sourceWatchlistIds": [1], "targetWatchlistId": null}),
                "Expected number, received null",
            ),
        ];
        for (input, expected_message) in cases {
            assert_eq!(
                parse_merge_entry(&input).expect_err("should fail"),
                expected_message
            );
        }
        let request = parse_merge_entry(
            &json!({"sourceWatchlistIds": [2, 2, 3], "newWatchlistName": "  Merged Queue  "}),
        )
        .expect("valid");
        assert_eq!(request.sources.len(), 3);
    }
}
