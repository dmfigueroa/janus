use super::{McpCallError, common::*};
use crate::features::watchlists::{
    RemovalResult, Watchlists,
    addition::InsertionIntent,
    merge::{MergeInput, MergeInputTarget, MergeOutcome, MergeRequest},
    movement::{MoveFailure, MoveResult, MoveSource},
    write::{remove_item_in, remove_parent_in},
};
use rmcp::model::Tool;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

const TARGET_REQUIRED: &str = "Provide either an existing target watchlist ID or a new target name.";
const MERGE_INTERNAL_ERROR: &str = "The merge failed. No changes were made for this operation.";

#[derive(Clone, Copy)]
pub(super) enum Op {
    RemoveItem,
    RemoveParent,
    Merge,
    MoveItem,
    MoveParent,
}

static TOOLS: LazyLock<[(Op, Tool); 5]> = LazyLock::new(|| {
    let destructive = ann(false, true, Some(false));
    let move_tool = |parent: bool| {
        let (name, title, description, destructive_flag, echo): (_, _, _, _, &[(&str, &str)]) = if parent {
            (
                "move_watchlist_parents",
                "Move whole watchlist parent groups",
                "Move every watchlist item belonging to one or more parents, such as all episodes of a TV series, from an explicit watchlist to an explicit destination watchlist as one requested operation. Each move targets a source watchlist and parent identity, moves the parent and its children together, and is processed independently, returning an ordered result that reports the parent and the number of items moved. Janus preserves its duplicate-prevention and destination-ordering rules: a custom-ordered destination requires an explicit position (beginning, end, before, or after), and a duplicate target is rejected without changing the source. This is a bulk operation and is distinct from move_watchlist_items, which moves a single item at a time.",
                true,
                &[("watchlistId", "number"), ("parentId", "string")],
            )
        } else {
            (
                "move_watchlist_items",
                "Move watchlist items",
                "Move one or more individual watchlist items from their current watchlist to an explicit destination watchlist by their stable internal Janus watchlist item ID. Each move targets a single item, never moves sibling items or the whole parent group, and is processed independently, returning an ordered result. Janus preserves its duplicate-prevention and destination-ordering rules: a custom-ordered destination requires an explicit position (beginning, end, before, or after), and a duplicate target is rejected without changing the source. To move every item of a series or other parent together, use move_watchlist_parents instead.",
                false,
                &[("watchlistItemId", "number")],
            )
        };
        let mut entry = Map::from_iter([
            ("destinationWatchlistId".into(), int()),
            ("position".into(), enm(&["beginning", "end", "before", "after"])),
            ("referenceItemId".into(), pos()),
        ]);
        let mut extra = vec![("destinationWatchlistId", n()), ("affectedCount", n())];
        for &(key, kind) in echo {
            entry.insert(key.into(), if kind == "number" { int() } else { s() });
            extra.push((key, json!({"type": kind})));
        }
        build_tool(
            name,
            title,
            description,
            batch_in("moves", json!({"type": "object", "properties": entry})),
            batch_out(&extra),
            ann(false, destructive_flag, Some(false)),
        )
    };
    [
        (
            Op::RemoveItem,
            build_tool(
                "remove_watchlist_items",
                "Remove watchlist items",
                "Remove one or more individual watchlist items from a watchlist by their stable internal Janus watchlist item ID. Each removal targets a single item within an explicit watchlist and never removes sibling items or every item belonging to a parent; it is processed independently and returns an ordered result. This is irreversible; removed items cannot be restored. To remove every item of a series or other parent, use remove_watchlist_parents instead.",
                batch_in(
                    "removals",
                    json!({"type": "object", "properties": {"watchlistId": int(), "watchlistItemId": int()}}),
                ),
                batch_out(&[("watchlistId", n()), ("affectedCount", n()), ("watchlistItemId", n())]),
                destructive.clone(),
            ),
        ),
        (
            Op::RemoveParent,
            build_tool(
                "remove_watchlist_parents",
                "Remove whole watchlist parent groups",
                "Remove every watchlist item belonging to one or more parents, such as all episodes of a TV series, from an explicit watchlist. Each removal targets a watchlist and parent identity and is processed independently, returning an ordered result that reports the parent and the number of items removed. This is irreversible and removes all items of the selected parent; it is distinct from remove_watchlist_items, which removes a single item at a time.",
                batch_in("removals", json!({"type": "object", "properties": {"watchlistId": int(), "parentId": s()}})),
                batch_out(&[("watchlistId", n()), ("affectedCount", n()), ("parentId", s())]),
                destructive.clone(),
            ),
        ),
        (
            Op::Merge,
            build_tool(
                "merge_watchlists",
                "Merge watchlists",
                "Merge explicit source watchlists into an existing target or a newly named target. Non-target source watchlists are permanently deleted. Each merge is atomic and processed independently in order; failures leave that merge unchanged. Do not retry a successful merge because its sources no longer exist.",
                batch_in(
                    "merges",
                    json!({"type": "object", "properties": {"sourceWatchlistIds": arr(n()), "targetWatchlistId": n(), "newWatchlistName": s()}}),
                ),
                batch_out(&[("targetWatchlistId", n()), ("deletedSourceWatchlistIds", arr(n()))]),
                destructive,
            ),
        ),
        (Op::MoveItem, move_tool(false)),
        (Op::MoveParent, move_tool(true)),
    ]
});

pub(super) fn tools() -> &'static [(Op, Tool)] {
    &*TOOLS
}

pub(super) async fn call(lists: &Watchlists, op: Op, arguments: Map<String, Value>) -> Result<Value, McpCallError> {
    match op {
        Op::RemoveItem => call_remove(lists, false, arguments).await,
        Op::RemoveParent => call_remove(lists, true, arguments).await,
        Op::Merge => call_merge(lists, arguments).await,
        Op::MoveItem => call_move(lists, false, arguments).await,
        Op::MoveParent => call_move(lists, true, arguments).await,
    }
}

async fn call_remove(lists: &Watchlists, parent: bool, arguments: Map<String, Value>) -> Result<Value, McpCallError> {
    enum Cmd {
        Item(i64, i64),
        Parent(i64, String),
    }
    let entries = non_empty_array(&arguments, "removals", "removals must be a non-empty array.")?;
    let label = if parent { "remove_watchlist_parents" } else { "remove_watchlist_items" };
    let parsed = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            if entry.is_null() {
                return Err(internal_row(index));
            }
            let object = entry.as_object();
            let raw_wl = object.and_then(|map| map.get("watchlistId"));
            let wl = raw_wl.and_then(json_integer);
            if parent {
                let pid = object.and_then(|map| map.get("parentId")).and_then(Value::as_str);
                if let (Some(watchlist_id), Some(parent_id)) = (wl, pid) {
                    return Ok(Cmd::Parent(watchlist_id, parent_id.to_owned()));
                }
                let mut row = batch_row(index, false, "validation_error", "watchlistId and parentId are required.");
                row["affectedCount"] = json!(0);
                echo_number(&mut row, "watchlistId", raw_wl);
                if let Some(parent_id) = pid {
                    row["parentId"] = json!(parent_id);
                }
                Err(row)
            } else {
                let raw_item = object.and_then(|map| map.get("watchlistItemId"));
                if let (Some(watchlist_id), Some(item_id)) = (wl, raw_item.and_then(json_integer)) {
                    return Ok(Cmd::Item(watchlist_id, item_id));
                }
                let mut row =
                    batch_row(index, false, "validation_error", "watchlistId and watchlistItemId are required.");
                row["affectedCount"] = json!(0);
                echo_number(&mut row, "watchlistId", raw_wl);
                echo_number(&mut row, "watchlistItemId", raw_item);
                Err(row)
            }
        })
        .collect();
    let results = run_transactional_batch(
        lists,
        label,
        parsed,
        |transaction, index, command, touched| {
            Box::pin(async move {
                let outcome = match command {
                    Cmd::Item(watchlist_id, item_id) => {
                        remove_item_in(transaction, watchlist_id, item_id).await.map(|res| {
                            (
                                watchlist_id,
                                res.removed_count,
                                RemovalResult::item_message().to_owned(),
                                ("watchlistItemId", json!(item_id)),
                            )
                        })
                    }
                    Cmd::Parent(watchlist_id, parent_id) => {
                        remove_parent_in(transaction, watchlist_id, &parent_id).await.map(|res| {
                            (watchlist_id, res.removed_count, res.parent_message(), ("parentId", json!(parent_id)))
                        })
                    }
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

fn echo_number(row: &mut Value, key: &str, raw: Option<&Value>) {
    if let Some(value) = raw.filter(|value| value.is_number()) {
        row[key] = json_integer(value).map_or_else(|| value.clone(), |int| json!(int));
    }
}

async fn call_merge(lists: &Watchlists, arguments: Map<String, Value>) -> Result<Value, McpCallError> {
    let merges = non_empty_array(&arguments, "merges", "Array must contain at least 1 element(s)")?;
    let mut results = Vec::with_capacity(merges.len());
    for (index, entry) in merges.iter().enumerate() {
        results.push(match parse_merge_entry(entry) {
            Err(message) => batch_row(index, false, "validation_error", message),
            Ok(request) => match lists.merge(request).await {
                Ok(MergeOutcome::Merged { target_id, deleted_source_ids }) => {
                    let mut row = batch_row(index, true, "merged", "Watchlists merged.");
                    row["targetWatchlistId"] = json!(target_id);
                    row["deletedSourceWatchlistIds"] = json!(deleted_source_ids);
                    row
                }
                Ok(MergeOutcome::Rejected(rejection)) => batch_row(
                    index,
                    false,
                    if rejection.code.as_str() == "not_found" { "not_found" } else { "validation_error" },
                    rejection.message,
                ),
                Err(error) => {
                    eprintln!("MCP merge_watchlists database error at index {index}: {error}");
                    batch_row(index, false, "internal_error", MERGE_INTERNAL_ERROR)
                }
            },
        });
    }
    Ok(json!({"results": results}))
}

fn parse_merge_entry(value: &Value) -> Result<MergeRequest, String> {
    let object = value.as_object().ok_or_else(|| expected("object", value))?;
    let sources: Vec<&Value> = match object.get("sourceWatchlistIds") {
        None => Vec::new(),
        Some(raw) => {
            let items = raw.as_array().ok_or_else(|| expected("array", raw))?;
            for item in items {
                item.as_f64().filter(|num| num.is_finite()).ok_or_else(|| expected("number", item))?;
            }
            items.iter().collect()
        }
    };
    let target_raw = object
        .get("targetWatchlistId")
        .map(|raw| raw.as_f64().filter(|num| num.is_finite()).map(|_| raw).ok_or_else(|| expected("number", raw)))
        .transpose()?;
    let new_name = object
        .get("newWatchlistName")
        .map(|raw| raw.as_str().map(str::to_owned).ok_or_else(|| expected("string", raw)))
        .transpose()?;
    let target = match (target_raw, new_name) {
        (Some(_), Some(_)) | (None, None) => return Err(TARGET_REQUIRED.to_owned()),
        (Some(raw), None) => Ok(raw),
        (None, Some(name)) => Err(name),
    };
    if sources.is_empty() {
        return Err("At least one source watchlist must be selected".to_owned());
    }
    let source_watchlist_ids = sources.into_iter().map(zod_positive_int).collect::<Result<Vec<_>, _>>()?;
    let target = match target {
        Ok(raw) => MergeInputTarget::Existing(zod_positive_int(raw)?),
        Err(name) if name.trim().is_empty() => return Err("Name is required".to_owned()),
        Err(name) => MergeInputTarget::New(name),
    };
    MergeRequest::try_from(MergeInput { source_watchlist_ids, target }).map_err(|rejection| rejection.message)
}

async fn call_move(lists: &Watchlists, parent: bool, arguments: Map<String, Value>) -> Result<Value, McpCallError> {
    let entries = non_empty_array(&arguments, "moves", "moves must be a non-empty array.")?;
    let echo: &[(&str, &str)] = if parent {
        &[("watchlistId", "number"), ("parentId", "string"), ("destinationWatchlistId", "number")]
    } else {
        &[("watchlistItemId", "number"), ("destinationWatchlistId", "number")]
    };
    let mut results = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        if entry.is_null() {
            results.push(internal_row(index));
            continue;
        }
        let mut result = match parse_move(entry, parent) {
            Ok((source, destination, insertion)) => {
                let outcome = lists.move_items(source, destination, insertion).await;
                if matches!(outcome, MoveResult::Rejected(MoveFailure::InternalError)) {
                    results.push(internal_row(index));
                    continue;
                }
                let mut row = batch_row(index, outcome.success(), outcome.code(), outcome.message());
                row["affectedCount"] = json!(outcome.affected_count());
                row
            }
            Err(message) => {
                let mut row = batch_row(index, false, "validation_error", message);
                row["affectedCount"] = json!(0);
                row
            }
        };
        for &(key, kind) in echo {
            if let Some(value) =
                entry.get(key).filter(|value| if kind == "number" { value.is_number() } else { value.is_string() })
            {
                result[key] = value.clone();
            }
        }
        results.push(result);
    }
    Ok(json!({"results": results}))
}

fn parse_move(entry: &Value, parent: bool) -> Result<(MoveSource<'_>, i64, Option<InsertionIntent>), String> {
    let required = if parent {
        "watchlistId, parentId, and destinationWatchlistId are required."
    } else {
        "watchlistItemId and destinationWatchlistId are required."
    };
    let object = entry.as_object().ok_or(required)?;
    if let Some(reference) = object.get("referenceItemId") {
        zod_positive_int(reference)?;
    }
    let destination = object.get("destinationWatchlistId").and_then(json_integer).ok_or(required)?;
    let source = if parent {
        MoveSource::Parent {
            watchlist_id: object.get("watchlistId").and_then(json_integer).ok_or(required)?,
            parent_id: object.get("parentId").and_then(Value::as_str).ok_or(required)?,
        }
    } else {
        MoveSource::Item {
            watchlist_id: None,
            item_id: object.get("watchlistItemId").and_then(json_integer).ok_or(required)?,
        }
    };
    Ok((source, destination, parse_insertion(object, "position", false, required, true)?))
}

#[cfg(test)]
mod tests {
    use super::parse_merge_entry;
    use serde_json::json;

    #[test]
    fn first_issue_matches_zod() {
        for (input, message) in [
            (json!(null), "Expected object, received null"),
            (json!({}), "Provide either an existing target watchlist ID or a new target name."),
            (
                json!({"sourceWatchlistIds": [1]}),
                "Provide either an existing target watchlist ID or a new target name.",
            ),
            (json!({"newWatchlistName": "  "}), "At least one source watchlist must be selected"),
            (json!({"sourceWatchlistIds": [1], "newWatchlistName": "   "}), "Name is required"),
            (
                json!({"sourceWatchlistIds": [], "newWatchlistName": "Name"}),
                "At least one source watchlist must be selected",
            ),
            (
                json!({"sourceWatchlistIds": [1], "targetWatchlistId": 1, "newWatchlistName": "Invalid"}),
                "Provide either an existing target watchlist ID or a new target name.",
            ),
            (json!({"sourceWatchlistIds": [1], "targetWatchlistId": "invalid"}), "Expected number, received string"),
            (json!({"sourceWatchlistIds": [1.5], "targetWatchlistId": 1}), "Expected integer, received float"),
            (json!({"sourceWatchlistIds": [0], "targetWatchlistId": 1}), "Number must be greater than 0"),
            (json!({"sourceWatchlistIds": [0, 1.5], "targetWatchlistId": 1}), "Number must be greater than 0"),
            (json!({"sourceWatchlistIds": "nope", "newWatchlistName": "N"}), "Expected array, received string"),
            (json!({"sourceWatchlistIds": [1], "newWatchlistName": 5}), "Expected string, received number"),
            (json!({"sourceWatchlistIds": [1], "targetWatchlistId": null}), "Expected number, received null"),
        ] {
            assert_eq!(parse_merge_entry(&input).expect_err("should fail"), message);
        }
        assert_eq!(
            parse_merge_entry(&json!({"sourceWatchlistIds": [2, 2, 3], "newWatchlistName": "  Merged Queue  "}))
                .expect("valid")
                .sources
                .len(),
            3
        );
    }
}
