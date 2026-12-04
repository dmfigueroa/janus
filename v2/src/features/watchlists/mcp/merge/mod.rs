//! `merge_watchlists`: independent ordered merges with v1's batch envelope.

mod parse;

use super::{StructuredEnvelope, WatchlistMcp, object_schema, output_schema};
use crate::features::watchlists::merge::MergeOutcome;
use futures::{
    future::BoxFuture,
    stream::{self, StreamExt},
};
use parse::parse_merge_entry;
use rmcp::{
    handler::server::{
        tool::{ToolRoute, ToolRouter},
        wrapper::Parameters,
    },
    model::{Tool, ToolAnnotations},
};
use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::{Map, Value, json};
use std::sync::Arc;

const INTERNAL_ERROR_MESSAGE: &str = "The merge failed. No changes were made for this operation.";
const MERGED_MESSAGE: &str = "Watchlists merged.";

pub(in crate::features::watchlists::mcp) fn router() -> ToolRouter<WatchlistMcp> {
    let destructive = ToolAnnotations::new()
        .read_only(false)
        .destructive(true)
        .idempotent(false);
    ToolRouter::new().with_route(ToolRoute::new(
        Tool::new(
            "merge_watchlists",
            "Merge explicit source watchlists into an existing target or a newly named target. Non-target source watchlists are permanently deleted. Each merge is atomic and processed independently in order; failures leave that merge unchanged. Do not retry a successful merge because its sources no longer exist.",
            merges_input_schema(),
        )
        .with_title("Merge watchlists")
        .with_annotations(destructive)
        .with_raw_output_schema(merges_output_schema()),
        merge_watchlists,
    ))
}

fn merges_input_schema() -> Map<String, Value> {
    object_schema(
        json!({
            "merges": {
                "type": "array",
                "minItems": 1,
                "items": {
                    "type": "object",
                    "properties": {
                        "sourceWatchlistIds": {
                            "type": "array",
                            "items": { "type": "number" }
                        },
                        "targetWatchlistId": { "type": "number" },
                        "newWatchlistName": { "type": "string" }
                    }
                }
            }
        }),
        json!(["merges"]),
    )
}

fn merges_output_schema() -> Arc<Map<String, Value>> {
    output_schema(
        json!({
            "results": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "index": { "type": "integer", "minimum": 0 },
                        "success": { "type": "boolean" },
                        "code": { "type": "string" },
                        "message": { "type": "string" },
                        "targetWatchlistId": { "type": "number" },
                        "deletedSourceWatchlistIds": {
                            "type": "array",
                            "items": { "type": "number" }
                        }
                    },
                    "required": ["index", "success", "code", "message"]
                }
            }
        }),
        Some(json!(["results"])),
    )
}

#[derive(Deserialize)]
struct MergesArgs {
    #[serde(deserialize_with = "deserialize_non_empty")]
    merges: Vec<Value>,
}

fn deserialize_non_empty<'de, D>(deserializer: D) -> Result<Vec<Value>, D::Error>
where
    D: Deserializer<'de>,
{
    let merges = Vec::<Value>::deserialize(deserializer)?;
    if merges.is_empty() {
        return Err(de::Error::custom(
            "Array must contain at least 1 element(s)",
        ));
    }
    Ok(merges)
}

fn merge_watchlists(
    mcp: &WatchlistMcp,
    Parameters(args): Parameters<MergesArgs>,
) -> BoxFuture<'_, StructuredEnvelope<BatchEnvelope>> {
    let lists = mcp.lists.clone();
    Box::pin(async move {
        let results = stream::iter(args.merges.into_iter().enumerate())
            .then(move |(index, value)| {
                let lists = lists.clone();
                async move {
                    let outcome = match parse_merge_entry(&value) {
                        Err(message) => MergeEntryOutcome::validation_error(message),
                        Ok(request) => match lists.merge(request).await {
                            Ok(MergeOutcome::Merged {
                                target_id,
                                deleted_source_ids,
                            }) => MergeEntryOutcome::merged(target_id, deleted_source_ids),
                            Ok(MergeOutcome::Rejected(rejection)) => MergeEntryOutcome::rejected(
                                rejection.code.as_str(),
                                rejection.message,
                            ),
                            Err(error) => {
                                eprintln!(
                                    "MCP merge_watchlists database error at index {index}: {error}"
                                );
                                MergeEntryOutcome::internal_error()
                            }
                        },
                    };
                    BatchResult { index, outcome }
                }
            })
            .collect()
            .await;
        StructuredEnvelope(BatchEnvelope { results })
    })
}

#[derive(Serialize)]
struct BatchEnvelope {
    results: Vec<BatchResult>,
}

#[derive(Serialize)]
struct BatchResult {
    index: usize,
    #[serde(flatten)]
    outcome: MergeEntryOutcome,
}

#[derive(Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
enum MergeEntryOutcome {
    Merged {
        success: bool,
        message: &'static str,
        #[serde(rename = "targetWatchlistId")]
        target_watchlist_id: i64,
        #[serde(rename = "deletedSourceWatchlistIds")]
        deleted_source_watchlist_ids: Vec<i64>,
    },
    ValidationError {
        success: bool,
        message: String,
    },
    NotFound {
        success: bool,
        message: String,
    },
    InternalError {
        success: bool,
        message: &'static str,
    },
}

impl MergeEntryOutcome {
    fn merged(target_id: i64, deleted_source_ids: Vec<i64>) -> Self {
        Self::Merged {
            success: true,
            message: MERGED_MESSAGE,
            target_watchlist_id: target_id,
            deleted_source_watchlist_ids: deleted_source_ids,
        }
    }

    fn validation_error(message: String) -> Self {
        Self::ValidationError {
            success: false,
            message,
        }
    }

    fn rejected(code: &str, message: String) -> Self {
        match code {
            "not_found" => Self::NotFound {
                success: false,
                message,
            },
            _ => Self::validation_error(message),
        }
    }

    fn internal_error() -> Self {
        Self::InternalError {
            success: false,
            message: INTERNAL_ERROR_MESSAGE,
        }
    }
}
