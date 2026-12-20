use super::McpCallError;
use super::batch::INTERNAL_ERROR_MESSAGE;
use super::parse::{json_integer, non_empty_array, parse_insertion};
use super::schema::{annotations, batch_input, batch_output, build_tool};
use crate::features::watchlists::Watchlists;
use crate::features::watchlists::addition::InsertionIntent;
use crate::features::watchlists::movement::{MoveFailure, MoveResult, MoveSource};
use rmcp::model::Tool;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

#[derive(Clone, Copy)]
pub(super) enum Target {
    Item,
    Parent,
}

impl Target {
    fn echo_fields(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Item => &[("watchlistItemId", "number")],
            Self::Parent => &[("watchlistId", "number"), ("parentId", "string")],
        }
    }
}

static TOOLS: LazyLock<[(Target, Tool); 2]> = LazyLock::new(|| {
    [
        (Target::Item, make_tool(Target::Item)),
        (Target::Parent, make_tool(Target::Parent)),
    ]
});

pub(super) fn tools() -> &'static [(Target, Tool)] {
    &*TOOLS
}

fn make_tool(target: Target) -> Tool {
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
        (
            "destinationWatchlistId".into(),
            json!({ "type": "integer" }),
        ),
        (
            "position".into(),
            json!({ "type": "string", "enum": ["beginning", "end", "before", "after"] }),
        ),
        (
            "referenceItemId".into(),
            json!({ "type": "integer", "minimum": 1 }),
        ),
    ]);
    let mut extra = vec![
        ("destinationWatchlistId", json!({ "type": "number" })),
        ("affectedCount", json!({ "type": "number" })),
    ];
    for (key, kind) in target.echo_fields() {
        entry.insert(
            (*key).into(),
            json!({ "type": if *kind == "number" { "integer" } else { kind } }),
        );
        extra.push((key, json!({ "type": kind })));
    }
    build_tool(
        name,
        title,
        description,
        batch_input("moves", json!({ "type": "object", "properties": entry })),
        batch_output(&extra),
        annotations(false, destructive, Some(false)),
    )
}

pub(super) async fn call(
    lists: &Watchlists,
    target: Target,
    arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    let entries = non_empty_array(&arguments, "moves", "moves must be a non-empty array.")?;
    let mut results = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        results.push(move_entry(lists, index, entry, target).await);
    }
    Ok(json!({ "results": results }))
}

async fn move_entry(lists: &Watchlists, index: usize, entry: &Value, target: Target) -> Value {
    if entry.is_null() {
        return json!({ "index": index, "success": false, "code": "internal_error", "message": INTERNAL_ERROR_MESSAGE });
    }
    let mut result = match parse_command(entry, target) {
        Ok((source, destination, insertion)) => {
            let outcome = lists.move_items(source, destination, insertion).await;
            if matches!(outcome, MoveResult::Rejected(MoveFailure::InternalError)) {
                return json!({ "index": index, "success": false, "code": "internal_error", "message": INTERNAL_ERROR_MESSAGE });
            }
            json!({ "index": index, "success": outcome.success(), "code": outcome.code(), "message": outcome.message(), "affectedCount": outcome.affected_count() })
        }
        Err(message) => {
            json!({ "index": index, "success": false, "code": "validation_error", "message": message, "affectedCount": 0 })
        }
    };
    for (key, kind) in target
        .echo_fields()
        .iter()
        .copied()
        .chain([("destinationWatchlistId", "number")])
    {
        if let Some(value) = entry.get(key).filter(|value| {
            if kind == "number" {
                value.is_number()
            } else {
                value.is_string()
            }
        }) {
            result[key] = value.clone();
        }
    }
    result
}

fn parse_command(
    entry: &Value,
    target: Target,
) -> Result<(MoveSource<'_>, i64, Option<InsertionIntent>), String> {
    let required = match target {
        Target::Item => "watchlistItemId and destinationWatchlistId are required.",
        Target::Parent => "watchlistId, parentId, and destinationWatchlistId are required.",
    };
    let object = entry.as_object().ok_or(required)?;
    if let Some(reference) = object.get("referenceItemId") {
        super::parse::zod_positive_int(reference)?;
    }
    let destination = object
        .get("destinationWatchlistId")
        .and_then(json_integer)
        .ok_or(required)?;
    let source = match target {
        Target::Item => MoveSource::Item {
            watchlist_id: None,
            item_id: object
                .get("watchlistItemId")
                .and_then(json_integer)
                .ok_or(required)?,
        },
        Target::Parent => MoveSource::Parent {
            watchlist_id: object
                .get("watchlistId")
                .and_then(json_integer)
                .ok_or(required)?,
            parent_id: object
                .get("parentId")
                .and_then(Value::as_str)
                .ok_or(required)?,
        },
    };
    let insertion = parse_insertion(object, "position", false, required, true)?;
    Ok((source, destination, insertion))
}
