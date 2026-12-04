//! Watchlist-id batch tools. Delete isolates a bad id inside its own result row.
//! Skip still rejects the whole call when any id is not a positive integer.

use super::{batched::BatchEntry, object_schema};
use crate::features::watchlists::{DeleteOutcome, SkipOutcome, Watchlists};
use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{Map, Number, Value, json};
use std::sync::Arc;

pub(super) enum DeleteAttempt {
    Ready(i64),
    Invalid {
        watchlist_id: Option<Number>,
        message: &'static str,
    },
}

/// Classifies one `watchlistIds` entry.
///
/// Messages match Zod `z.number().int().positive()` so a bad id stays in its own
/// `validation_error` row and the rest of the batch still runs.
pub(super) fn parse_delete(entry: &Value) -> DeleteAttempt {
    let Some(number) = entry.as_number() else {
        return DeleteAttempt::Invalid {
            watchlist_id: None,
            message: expected_number(entry),
        };
    };
    let Some(watchlist_id) = integer(number) else {
        return DeleteAttempt::Invalid {
            watchlist_id: Some(number.clone()),
            message: "Expected integer, received float",
        };
    };
    if watchlist_id <= 0 {
        return DeleteAttempt::Invalid {
            watchlist_id: Some(number.clone()),
            message: "Number must be greater than 0",
        };
    }
    DeleteAttempt::Ready(watchlist_id)
}

pub(super) async fn delete_entry(
    lists: &Watchlists,
    attempt: DeleteAttempt,
    index: usize,
) -> BatchEntry {
    let watchlist_id = match attempt {
        DeleteAttempt::Ready(watchlist_id) => watchlist_id,
        DeleteAttempt::Invalid {
            watchlist_id,
            message,
        } => {
            return identified(
                BatchEntry::failed("validation_error", message),
                watchlist_id,
            );
        }
    };
    match lists.delete_watchlist(watchlist_id).await {
        Ok(DeleteOutcome::Deleted) => {
            BatchEntry::done("deleted", "Watchlist deleted.").with_watchlist_id(watchlist_id)
        }
        Ok(DeleteOutcome::NotFound) => {
            BatchEntry::failed("not_found", "Watchlist not found.").with_watchlist_id(watchlist_id)
        }
        Err(error) => {
            eprintln!(
                "MCP delete failed for watchlist {watchlist_id}, batch entry {index}: {error}"
            );
            super::batched::internal_error()
        }
    }
}

pub(super) async fn skip_entry(lists: &Watchlists, watchlist_id: i64, index: usize) -> BatchEntry {
    match lists.skip_watchlist(watchlist_id).await {
        Ok(SkipOutcome::Skipped) => {
            BatchEntry::done("skipped", "Watchlist skipped.").with_watchlist_id(watchlist_id)
        }
        Ok(SkipOutcome::NotFound) => {
            BatchEntry::failed("not_found", "Watchlist not found.").with_watchlist_id(watchlist_id)
        }
        Ok(SkipOutcome::Paused) => {
            BatchEntry::failed("validation_error", "Paused watchlists cannot be skipped.")
                .with_watchlist_id(watchlist_id)
        }
        Err(error) => {
            eprintln!("MCP skip failed for watchlist {watchlist_id}, batch entry {index}: {error}");
            super::batched::internal_error()
        }
    }
}

pub(super) fn skip_tool(output_schema: Arc<Map<String, Value>>) -> Tool {
    let mut tool = Tool::new("skip_watchlists", "Skip watchlists", watchlist_id_schema());
    tool.title = Some("Skip watchlists".into());
    tool.description = Some("Skip one or more watchlists using Janus's existing recency behavior. Each requested watchlist is processed independently and returns an ordered result.".into());
    tool.output_schema = Some(output_schema);
    tool.annotations = Some(ToolAnnotations::new().read_only(false).destructive(false));
    tool
}

pub(super) fn delete_tool(output_schema: Arc<Map<String, Value>>) -> Tool {
    let mut tool = Tool::new(
        "delete_watchlists",
        "Delete watchlists",
        watchlist_id_schema(),
    );
    tool.title = Some("Delete watchlists".into());
    tool.description = Some("Permanently delete one or more watchlists and their watchlist items. Each requested watchlist is processed independently and returns an ordered result.".into());
    tool.output_schema = Some(output_schema);
    tool.annotations = Some(ToolAnnotations::new().read_only(false).destructive(true));
    tool
}

fn watchlist_id_schema() -> Map<String, Value> {
    object_schema(
        json!({
            "watchlistIds": {
                "type": "array",
                "minItems": 1,
                "items": {"type": "integer", "exclusiveMinimum": 0}
            }
        }),
        json!(["watchlistIds"]),
    )
}

/// Accepts integral JSON numbers such as `1.0`, as JavaScript does for v1's `z.number().int()`.
fn integer(number: &Number) -> Option<i64> {
    number.as_i64().or_else(|| {
        let value = number.as_f64()?;
        (value.fract() == 0.0 && value >= i64::MIN as f64 && value < i64::MAX as f64)
            .then_some(value as i64)
    })
}

fn identified(outcome: BatchEntry, watchlist_id: Option<Number>) -> BatchEntry {
    match watchlist_id {
        Some(watchlist_id) => outcome.with_watchlist_id(watchlist_id),
        None => outcome,
    }
}

fn expected_number(entry: &Value) -> &'static str {
    match entry {
        Value::Array(_) => "Expected number, received array",
        Value::Bool(_) => "Expected number, received boolean",
        Value::Null => "Expected number, received null",
        Value::Object(_) => "Expected number, received object",
        Value::String(_) => "Expected number, received string",
        Value::Number(_) => "Expected integer, received float",
    }
}
