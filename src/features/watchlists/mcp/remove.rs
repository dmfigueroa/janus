use super::{
    McpCallError,
    common::{
        ann, batch_in, batch_out, batch_row, build_tool, int, internal_row, n,
        run_transactional_batch, s,
    },
    parse::{json_integer, non_empty_array},
};
use crate::features::watchlists::{
    RemovalResult, Watchlists,
    remove::{remove_item_in, remove_parent_in},
};
use rmcp::model::Tool;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

#[derive(Clone, Copy)]
pub(super) enum Target {
    Item,
    Parent,
}

static TOOLS: LazyLock<[(Target, Tool); 2]> = LazyLock::new(|| {
    let destructive = ann(false, true, Some(false));
    [
        (
            Target::Item,
            build_tool(
                "remove_watchlist_items",
                "Remove watchlist items",
                "Remove one or more individual watchlist items from a watchlist by their stable internal Janus watchlist item ID. Each removal targets a single item within an explicit watchlist and never removes sibling items or every item belonging to a parent; it is processed independently and returns an ordered result. This is irreversible; removed items cannot be restored. To remove every item of a series or other parent, use remove_watchlist_parents instead.",
                batch_in(
                    "removals",
                    json!({"type": "object", "properties": {"watchlistId": int(), "watchlistItemId": int()}}),
                ),
                batch_out(&[
                    ("watchlistId", n()),
                    ("affectedCount", n()),
                    ("watchlistItemId", n()),
                ]),
                destructive.clone(),
            ),
        ),
        (
            Target::Parent,
            build_tool(
                "remove_watchlist_parents",
                "Remove whole watchlist parent groups",
                "Remove every watchlist item belonging to one or more parents, such as all episodes of a TV series, from an explicit watchlist. Each removal targets a watchlist and parent identity and is processed independently, returning an ordered result that reports the parent and the number of items removed. This is irreversible and removes all items of the selected parent; it is distinct from remove_watchlist_items, which removes a single item at a time.",
                batch_in(
                    "removals",
                    json!({"type": "object", "properties": {"watchlistId": int(), "parentId": s()}}),
                ),
                batch_out(&[
                    ("watchlistId", n()),
                    ("affectedCount", n()),
                    ("parentId", s()),
                ]),
                destructive,
            ),
        ),
    ]
});

pub(super) fn tools() -> &'static [(Target, Tool)] {
    &*TOOLS
}

enum Command {
    Item {
        watchlist_id: i64,
        item_id: i64,
    },
    Parent {
        watchlist_id: i64,
        parent_id: String,
    },
}

pub(super) async fn call(
    lists: &Watchlists,
    target: Target,
    arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    let entries = non_empty_array(
        &arguments,
        "removals",
        "removals must be a non-empty array.",
    )?;
    let label = match target {
        Target::Item => "remove_watchlist_items",
        Target::Parent => "remove_watchlist_parents",
    };
    let parsed = entries
        .iter()
        .enumerate()
        .map(|(i, e)| parse_entry(i, e, target))
        .collect();
    let results = run_transactional_batch(
        lists,
        label,
        parsed,
        |transaction, index, command, touched| {
            Box::pin(async move {
                let outcome = match command {
                    Command::Item {
                        watchlist_id,
                        item_id,
                    } => remove_item_in(transaction, watchlist_id, item_id)
                        .await
                        .map(|r| {
                            (
                                watchlist_id,
                                r.removed_count,
                                RemovalResult::item_message().to_owned(),
                                ("watchlistItemId", json!(item_id)),
                            )
                        }),
                    Command::Parent {
                        watchlist_id,
                        parent_id,
                    } => remove_parent_in(transaction, watchlist_id, &parent_id)
                        .await
                        .map(|r| {
                            (
                                watchlist_id,
                                r.removed_count,
                                r.parent_message(),
                                ("parentId", json!(parent_id)),
                            )
                        }),
                };
                match outcome {
                    Ok((watchlist_id, count, message, (key, value))) => {
                        if count > 0 {
                            touched.insert(watchlist_id);
                        }
                        let mut row = batch_row(index, true, "removed", message);
                        row["watchlistId"] = json!(watchlist_id);
                        row["affectedCount"] = json!(count);
                        row[key] = value;
                        row
                    }
                    Err(error) => {
                        eprintln!("MCP {label} database error at index {index}: {error}");
                        internal_row(index)
                    }
                }
            })
        },
        internal_row,
        |index, outcome| *outcome = internal_row(index),
    )
    .await;
    Ok(json!({"results": results}))
}

fn parse_entry(index: usize, entry: &Value, target: Target) -> Result<Command, Value> {
    if entry.is_null() {
        return Err(internal_row(index));
    }
    let object = entry.as_object();
    let raw_watchlist = object.and_then(|m| m.get("watchlistId"));
    let watchlist_id = raw_watchlist.and_then(json_integer);
    match target {
        Target::Item => {
            let raw_item = object.and_then(|m| m.get("watchlistItemId"));
            if let (Some(watchlist_id), Some(item_id)) =
                (watchlist_id, raw_item.and_then(json_integer))
            {
                return Ok(Command::Item {
                    watchlist_id,
                    item_id,
                });
            }
            let mut row = batch_row(
                index,
                false,
                "validation_error",
                "watchlistId and watchlistItemId are required.",
            );
            row["affectedCount"] = json!(0);
            echo_number(&mut row, "watchlistId", raw_watchlist);
            echo_number(&mut row, "watchlistItemId", raw_item);
            Err(row)
        }
        Target::Parent => {
            let parent_id = object
                .and_then(|m| m.get("parentId"))
                .and_then(Value::as_str);
            if let (Some(watchlist_id), Some(parent_id)) = (watchlist_id, parent_id) {
                return Ok(Command::Parent {
                    watchlist_id,
                    parent_id: parent_id.to_owned(),
                });
            }
            let mut row = batch_row(
                index,
                false,
                "validation_error",
                "watchlistId and parentId are required.",
            );
            row["affectedCount"] = json!(0);
            echo_number(&mut row, "watchlistId", raw_watchlist);
            if let Some(parent_id) = parent_id {
                row["parentId"] = json!(parent_id);
            }
            Err(row)
        }
    }
}

fn echo_number(row: &mut Value, key: &str, raw: Option<&Value>) {
    if let Some(value) = raw.filter(|v| v.is_number()) {
        row[key] = json_integer(value).map_or_else(|| value.clone(), |i| json!(i));
    }
}
