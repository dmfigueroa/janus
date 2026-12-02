use crate::features::lineups::{
    Lineup, LineupErrorField, LineupReference, LineupRejection, LineupRejectionCode,
    SystemLineupKey,
};
use crate::features::watchlists::mcp::paged::summary_json;
use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::{Value, json};
use std::fmt;

const INTERNAL_ERROR_MESSAGE: &str =
    "The operation failed unexpectedly. Verify its state before retrying.";

#[derive(Clone, Copy, Debug)]
pub(super) struct PositiveId(pub i64);

impl<'de> Deserialize<'de> for PositiveId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PositiveIdVisitor;

        impl de::Visitor<'_> for PositiveIdVisitor {
            type Value = PositiveId;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a positive integer")
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
                (value > 0)
                    .then_some(PositiveId(value))
                    .ok_or_else(|| E::custom("expected positive integer"))
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
                i64::try_from(value)
                    .ok()
                    .filter(|&id| id > 0)
                    .map(PositiveId)
                    .ok_or_else(|| E::custom("expected positive integer"))
            }

            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
                (value.is_finite()
                    && value.fract() == 0.0
                    && value > 0.0
                    && value < i64::MAX as f64)
                    .then_some(PositiveId(value as i64))
                    .ok_or_else(|| E::custom("expected positive integer"))
            }
        }

        deserializer.deserialize_any(PositiveIdVisitor)
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(super) enum McpLineupReference {
    System { key: SystemLineupKey },
    Custom { id: PositiveId },
}

impl From<McpLineupReference> for LineupReference {
    fn from(reference: McpLineupReference) -> Self {
        match reference {
            McpLineupReference::System { key } => Self::System(key),
            McpLineupReference::Custom { id } => Self::Custom(id.0),
        }
    }
}

#[derive(Serialize)]
struct BatchRejectionEntry {
    index: usize,
    success: bool,
    code: LineupRejectionCode,
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<LineupErrorField>,
    message: String,
}

#[derive(Serialize)]
struct CommandRejectionBody {
    success: bool,
    code: LineupRejectionCode,
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<LineupErrorField>,
    message: String,
}

fn to_value(body: impl Serialize) -> Value {
    serde_json::to_value(body).expect("static MCP envelope structs always serialize")
}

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
    to_value(BatchRejectionEntry {
        index,
        success: false,
        code: rejection.code,
        field: rejection.field,
        message: rejection.message,
    })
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
        Err(rejection) => to_value(CommandRejectionBody {
            success: false,
            code: rejection.code,
            field: rejection.field,
            message: rejection.message,
        }),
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
            "systemKey": system.system_key,
            "reference": {
                "kind": "system",
                "key": system.system_key,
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
