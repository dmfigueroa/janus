mod parse;

use super::{StructuredEnvelope, WatchlistMcp, object_schema, output_schema};
use crate::features::watchlists::movement::{MoveFailure, MoveResult};
use futures::{
    future::BoxFuture,
    stream::{self, StreamExt},
};
use rmcp::{
    handler::server::{
        tool::{ToolRoute, ToolRouter},
        wrapper::Parameters,
    },
    model::{Tool, ToolAnnotations},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

const INTERNAL_ERROR_MESSAGE: &str =
    "The operation failed unexpectedly. Verify its state before retrying.";

#[derive(Clone, Copy)]
enum Target {
    Item,
    Parent,
}

pub(super) fn router() -> ToolRouter<WatchlistMcp> {
    ToolRouter::new()
        .with_route(ToolRoute::new(tool(Target::Item), move_items))
        .with_route(ToolRoute::new(tool(Target::Parent), move_parents))
}

fn tool(target: Target) -> Tool {
    let (name, title, description, destructive) = match target {
        Target::Item => (
            "move_watchlist_items",
            "Move watchlist items",
            "Move one or more individual watchlist items from their current watchlist to an explicit destination watchlist by their stable internal Janus watchlist item ID. Each move targets a single item, never moves sibling items or the whole parent group, and is processed independently, returning an ordered result. Janus preserves its duplicate-prevention and destination-ordering rules: a custom-ordered destination requires an explicit position (beginning, end, before, or after), and a duplicate target is rejected without changing the source. To move every item of a series or other parent together, use move_watchlist_parents instead.",
            false,
        ),
        Target::Parent => (
            "move_watchlist_parents",
            "Move whole watchlist parent groups",
            "Move every watchlist item belonging to one or more parents, such as all episodes of a TV series, from an explicit watchlist to an explicit destination watchlist as one requested operation. Each move targets a source watchlist and parent identity, moves the parent and its children together, and is processed independently, returning an ordered result that reports the parent and the number of items moved. Janus preserves its duplicate-prevention and destination-ordering rules: a custom-ordered destination requires an explicit position (beginning, end, before, or after), and a duplicate target is rejected without changing the source. This is a bulk operation and is distinct from move_watchlist_items, which moves a single item at a time.",
            true,
        ),
    };
    let mut entry = Map::from_iter([
        ("destinationWatchlistId".into(), json!({"type": "integer"})),
        (
            "position".into(),
            json!({"type": "string", "enum": ["beginning", "end", "before", "after"]}),
        ),
        (
            "referenceItemId".into(),
            json!({"type": "integer", "minimum": 1}),
        ),
    ]);
    let mut result = Map::from_iter([
        ("index".into(), json!({"type": "integer", "minimum": 0})),
        ("success".into(), json!({"type": "boolean"})),
        ("code".into(), json!({"type": "string"})),
        ("message".into(), json!({"type": "string"})),
        ("destinationWatchlistId".into(), json!({"type": "number"})),
        ("affectedCount".into(), json!({"type": "number"})),
    ]);
    for (key, kind) in target.echo_fields() {
        let input_type = if *kind == "number" { "integer" } else { kind };
        entry.insert((*key).into(), json!({"type": input_type}));
        result.insert((*key).into(), json!({"type": kind}));
    }
    Tool::new(name, description, object_schema(
        json!({"moves": {"type": "array", "minItems": 1, "items": {"type": "object", "properties": entry}}}),
        json!(["moves"]),
    ))
    .with_title(title)
    .with_annotations(ToolAnnotations::new().read_only(false).destructive(destructive).idempotent(false))
    .with_raw_output_schema(output_schema(
        json!({"results": {"type": "array", "items": {
            "type": "object", "properties": result, "required": ["index", "success", "code", "message"]
        }}}),
        Some(json!(["results"])),
    ))
}

impl Target {
    fn echo_fields(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Item => &[("watchlistItemId", "number")],
            Self::Parent => &[("watchlistId", "number"), ("parentId", "string")],
        }
    }
}

#[derive(Deserialize)]
struct Moves {
    #[serde(deserialize_with = "non_empty_moves")]
    moves: Vec<Value>,
}

fn non_empty_moves<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Value>, D::Error> {
    let moves = Vec::deserialize(deserializer)?;
    if moves.is_empty() {
        return Err(serde::de::Error::custom("moves must be a non-empty array."));
    }
    Ok(moves)
}

fn move_items(
    mcp: &WatchlistMcp,
    Parameters(args): Parameters<Moves>,
) -> BoxFuture<'_, StructuredEnvelope<Value>> {
    Box::pin(run_moves(mcp, args, Target::Item))
}

fn move_parents(
    mcp: &WatchlistMcp,
    Parameters(args): Parameters<Moves>,
) -> BoxFuture<'_, StructuredEnvelope<Value>> {
    Box::pin(run_moves(mcp, args, Target::Parent))
}

async fn run_moves(mcp: &WatchlistMcp, args: Moves, target: Target) -> StructuredEnvelope<Value> {
    let results: Vec<_> = stream::iter(args.moves.into_iter().enumerate())
        .then(|(index, entry)| move_entry(mcp, index, entry, target))
        .collect()
        .await;
    StructuredEnvelope(json!({"results": results}))
}

async fn move_entry(mcp: &WatchlistMcp, index: usize, entry: Value, target: Target) -> Value {
    if entry.is_null() {
        return internal_error(index);
    }
    let mut result = match parse::command(&entry, target) {
        Ok((source, destination, insertion)) => {
            let outcome = mcp.lists.move_items(source, destination, &insertion).await;
            if matches!(outcome, MoveResult::Rejected(MoveFailure::InternalError)) {
                return internal_error(index);
            }
            Map::from_iter([
                ("success".into(), json!(outcome.success())),
                ("code".into(), json!(outcome.code())),
                ("message".into(), json!(outcome.message())),
                ("affectedCount".into(), json!(outcome.affected_count())),
            ])
        }
        Err(message) => Map::from_iter([
            ("success".into(), json!(false)),
            ("code".into(), json!("validation_error")),
            ("message".into(), json!(message)),
            ("affectedCount".into(), json!(0)),
        ]),
    };
    result.insert("index".into(), json!(index));
    for (key, kind) in target
        .echo_fields()
        .iter()
        .copied()
        .chain([("destinationWatchlistId", "number")])
    {
        if let Some(value) = entry.get(key).filter(|value| match kind {
            "number" => value.is_number(),
            _ => value.is_string(),
        }) {
            result.insert(key.into(), value.clone());
        }
    }
    Value::Object(result)
}

fn internal_error(index: usize) -> Value {
    json!({"index": index, "success": false, "code": "internal_error", "message": INTERNAL_ERROR_MESSAGE})
}
