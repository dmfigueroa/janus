use super::{
    McpCallError,
    batch::INTERNAL_ERROR_MESSAGE,
    paged::{summary_json, summary_schema},
    parse::{non_empty_array, positive_integer},
    schema::*,
};
use crate::features::lineups::{
    Lineup, LineupChanges, LineupError, LineupReference, LineupRejection, SystemLineupKey,
    create_custom_lineup, delete_lineup, read_lineup, read_lineups, reorder_lineups,
    set_lineup_watchlists, update_lineup,
};
use crate::features::watchlists::{Watchlists, discovery::media_type_strings};
use rmcp::model::Tool;
use serde_json::{Map, Value, json};
use std::{future::Future, sync::LazyLock};

#[derive(Clone, Copy)]
enum Op {
    List,
    Get,
    Create,
    Update,
    Delete,
    SetWatchlists,
    Reorder,
}

pub struct Contract {
    pub name: &'static str,
    pub tool: Tool,
    pub accepted: &'static [&'static str],
    operation: Op,
}

static CONTRACTS: LazyLock<Vec<Contract>> = LazyLock::new(build_contracts);
pub fn contract(name: &str) -> Option<&'static Contract> {
    CONTRACTS.iter().find(|c| c.name == name)
}
pub fn contracts() -> &'static [Contract] {
    &CONTRACTS
}

fn build_contracts() -> Vec<Contract> {
    let (media, keys) = (
        enm(&media_type_strings()),
        enm(&SystemLineupKey::all_as_str()),
    );
    let reference = json!({"anyOf": [
        req_obj(json!({"kind": {"type": "string", "const": "system"}, "key": keys})),
        req_obj(json!({"kind": {"type": "string", "const": "custom"}, "id": pos()})),
    ]});
    let summaries = arr(summary_schema(&media));
    let mut system = json!({"id": n(), "name": s(), "enabled": b(), "rank": n(), "reference": reference, "eligibleWatchlists": summaries, "eligibleCount": n()});
    let mut custom = system.clone();
    system["kind"] = json!({"type": "string", "const": "system"});
    system["systemKey"] = keys;
    custom["kind"] = json!({"type": "string", "const": "custom"});
    custom["systemKey"] = json!({"type": "null"});
    custom["configuredWatchlists"] = summaries;
    custom["configuredCount"] = n();
    let lineup = json!({"anyOf": [req_obj(system), req_obj(custom)]});
    let list_out = output(
        json!({"lineups": arr(lineup.clone())}),
        Some(json!(["lineups"])),
    );
    let get_out = output(
        json!({"success": b(), "lineup": lineup, "code": s(), "message": s()}),
        Some(json!(["success"])),
    );
    let batch_o = batch_out(&[("id", n()), ("field", s())]);
    let cmd_out = output(
        json!({"success": b(), "code": s(), "message": s(), "field": s()}),
        Some(json!(["success"])),
    );
    let r = |keys: &[&str]| Some(json!(keys));
    [
        ("list_lineups", "List lineups", "List all lineups in configured order.", obj(json!({}), None), list_out, ann(true, false, None), &[][..], Op::List),
        ("get_lineup", "Get lineup", "Read configured and eligible watchlists in a lineup.", obj(json!({"reference": reference}), r(&["reference"])), get_out, ann(true, false, None), &["reference"], Op::Get),
        ("create_lineups", "Create lineups", "Create custom lineups in order.", batch_in("lineups", json!({"type": "object", "properties": {"name": s()}, "required": ["name"]})), batch_o.clone(), ann(false, false, None), &["lineups"], Op::Create),
        ("update_lineups", "Update lineups", "Rename or enable lineups.", batch_in("lineups", json!({"type": "object", "properties": {"reference": reference, "name": s(), "enabled": b()}, "required": ["reference"]})), batch_o.clone(), ann(false, false, None), &["lineups"], Op::Update),
        ("delete_lineups", "Delete lineups", "Delete custom lineups without deleting watchlists.", batch_in("lineups", reference.clone()), batch_o, ann(false, true, None), &["lineups"], Op::Delete),
        ("set_lineup_watchlists", "Set lineup watchlists", "Replace all configured watchlists in a custom lineup.", obj(json!({"reference": reference, "watchlistIds": arr(pos())}), r(&["reference", "watchlistIds"])), cmd_out.clone(), ann(false, true, Some(true)), &["reference", "watchlistIds"], Op::SetWatchlists),
        ("reorder_lineups", "Reorder lineups", "Replace the complete order of all lineups.", obj(json!({"lineups": arr(reference)}), r(&["lineups"])), cmd_out, ann(false, false, Some(true)), &["lineups"], Op::Reorder),
    ]
    .into_iter()
    .map(|(name, title, desc, input, out, a, accepted, operation)| Contract { name, tool: build_tool(name, title, desc, input, out, a), accepted, operation })
    .collect()
}

pub(super) async fn call(
    lists: &Watchlists,
    contract: &Contract,
    mut arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    arguments.retain(|key, _| contract.accepted.contains(&key.as_str()));
    let fail = |tool: &'static str, msg: &'static str| {
        move |error| {
            eprintln!("MCP {tool} database error: {error}");
            McpCallError::Failure(msg.into())
        }
    };
    match contract.operation {
        Op::List => read_lineups(lists)
            .await
            .map(|l| list_envelope(&l))
            .map_err(fail("list_lineups", "Unable to load lineups.")),
        Op::Get => {
            let reference = parse_ref(arguments.get("reference"), "get_lineup")?;
            read_lineup(lists, reference)
                .await
                .map(|l| get_envelope(l.as_ref()))
                .map_err(fail("get_lineup", "Unable to load lineup."))
        }
        Op::Create => {
            run_batch("create_lineups", &arguments, |i, e| async move {
                match e.get("name").and_then(Value::as_str) {
                    Some(name) => create_custom_lineup(lists, name)
                        .await
                        .map(|id| batch_created_entry(i, id)),
                    None => Ok(batch_invalid_entry(i)),
                }
            })
            .await
        }
        Op::Update => {
            run_batch("update_lineups", &arguments, |i, e| async move {
                let parsed = (|| {
                    let map = e.as_object()?;
                    let name = match map.get("name") {
                        None => None,
                        Some(v) => Some(v.as_str()?.to_owned()),
                    };
                    let enabled = match map.get("enabled") {
                        None => None,
                        Some(v) => Some(v.as_bool()?),
                    };
                    Some((
                        parse_ref_value(map.get("reference")?)?,
                        LineupChanges { name, enabled },
                    ))
                })();
                match parsed {
                    Some((r, changes)) => update_lineup(lists, r, changes)
                        .await
                        .map(|()| batch_success_entry(i, "updated")),
                    None => Ok(batch_invalid_entry(i)),
                }
            })
            .await
        }
        Op::Delete => {
            run_batch("delete_lineups", &arguments, |i, e| async move {
                match parse_ref_value(e) {
                    Some(r) => delete_lineup(lists, r)
                        .await
                        .map(|()| batch_success_entry(i, "deleted")),
                    None => Ok(batch_invalid_entry(i)),
                }
            })
            .await
        }
        Op::SetWatchlists => {
            let reference = parse_ref(arguments.get("reference"), "set_lineup_watchlists")?;
            let ids = parse_list(
                &arguments,
                "watchlistIds",
                positive_integer,
                "set_lineup_watchlists: watchlistIds must be positive integers.",
            )?;
            Ok(run_cmd(
                "set_lineup_watchlists",
                set_lineup_watchlists(lists, reference, &ids).await,
            ))
        }
        Op::Reorder => {
            let refs = parse_list(
                &arguments,
                "lineups",
                parse_ref_value,
                "reorder_lineups: invalid lineup references.",
            )?;
            Ok(run_cmd(
                "reorder_lineups",
                reorder_lineups(lists, &refs).await,
            ))
        }
    }
}

fn parse_list<T>(
    args: &Map<String, Value>,
    key: &str,
    parse: impl Fn(&Value) -> Option<T>,
    detail: &str,
) -> Result<Vec<T>, McpCallError> {
    args.get(key)
        .and_then(Value::as_array)
        .and_then(|items| items.iter().map(parse).collect())
        .ok_or_else(|| McpCallError::InvalidRequest(format!("Invalid arguments for tool {detail}")))
}

fn parse_ref_value(value: &Value) -> Option<LineupReference> {
    let map = value.as_object()?;
    match map.get("kind")?.as_str()? {
        "system" => SystemLineupKey::parse(map.get("key")?.as_str()?).map(LineupReference::System),
        "custom" => positive_integer(map.get("id")?).map(LineupReference::Custom),
        _ => None,
    }
}

fn parse_ref(value: Option<&Value>, tool: &str) -> Result<LineupReference, McpCallError> {
    value.and_then(parse_ref_value).ok_or_else(|| {
        McpCallError::InvalidRequest(format!(
            "Invalid arguments for tool {tool}: invalid reference."
        ))
    })
}

fn run_cmd(tool: &str, outcome: Result<(), LineupError>) -> Value {
    match outcome {
        Ok(()) => command_envelope(Ok(())),
        Err(LineupError::Rejected(r)) => command_envelope(Err(r)),
        Err(LineupError::Database(e)) => {
            eprintln!("MCP {tool} database error: {e}");
            json!({"success": false, "code": "internal_error", "message": INTERNAL_ERROR_MESSAGE})
        }
    }
}

async fn run_batch<
    'a,
    F: Fn(usize, &'a Value) -> Fut,
    Fut: Future<Output = Result<Value, LineupError>>,
>(
    tool: &str,
    arguments: &'a Map<String, Value>,
    run_entry: F,
) -> Result<Value, McpCallError> {
    let entries = non_empty_array(
        arguments,
        "lineups",
        format!("Invalid arguments for tool {tool}: lineups must be a non-empty array."),
    )?;
    let mut results = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        results.push(match run_entry(index, entry).await {
            Ok(value) => value,
            Err(LineupError::Rejected(r)) => batch_rejection_entry(index, r),
            Err(LineupError::Database(e)) => { eprintln!("MCP {tool} database error at index {index}: {e}"); json!({"index": index, "success": false, "code": "internal_error", "message": INTERNAL_ERROR_MESSAGE}) }
        });
    }
    Ok(batch_envelope(results))
}

pub fn list_envelope(lineups: &[Lineup]) -> Value {
    json!({"lineups": lineups.iter().map(lineup_json).collect::<Vec<_>>()})
}
pub fn get_envelope(lineup: Option<&Lineup>) -> Value {
    lineup.map_or_else(
        || json!({"success": false, "code": "not_found", "message": "Lineup not found."}),
        |l| json!({"success": true, "lineup": lineup_json(l)}),
    )
}
pub fn batch_envelope(results: Vec<Value>) -> Value {
    json!({"results": results})
}
pub fn batch_created_entry(index: usize, id: i64) -> Value {
    json!({"index": index, "success": true, "id": id, "code": "created", "message": "Lineup updated."})
}
pub fn batch_success_entry(index: usize, code: &'static str) -> Value {
    json!({"index": index, "success": true, "code": code, "message": "Lineup updated."})
}
pub fn batch_rejection_entry(index: usize, rejection: LineupRejection) -> Value {
    rejection_json(rejection, Some(index))
}
pub fn batch_invalid_entry(index: usize) -> Value {
    json!({"index": index, "success": false, "code": "validation_error", "message": "Invalid lineup input."})
}
pub fn command_envelope(outcome: Result<(), LineupRejection>) -> Value {
    outcome.map_or_else(|r| rejection_json(r, None), |()| json!({"success": true}))
}

fn rejection_json(rejection: LineupRejection, index: Option<usize>) -> Value {
    let mut v = json!({"success": false, "code": rejection.code, "message": rejection.message});
    if let Some(i) = index {
        v["index"] = json!(i);
    }
    if let Some(f) = rejection.field {
        v["field"] = json!(f);
    }
    v
}

fn lineup_json(lineup: &Lineup) -> Value {
    let id = lineup.identity();
    let summaries = |list: &[crate::features::watchlists::WatchlistSummary]| {
        list.iter().map(summary_json).collect::<Vec<_>>()
    };
    match lineup {
        Lineup::System(l) => json!({
            "id": id.id, "name": id.name, "enabled": id.enabled, "rank": id.rank,
            "kind": "system", "systemKey": l.system_key, "reference": {"kind": "system", "key": l.system_key},
            "eligibleWatchlists": summaries(&l.eligible_watchlists), "eligibleCount": l.eligible_watchlists.len(),
        }),
        Lineup::Custom(l) => json!({
            "id": id.id, "name": id.name, "enabled": id.enabled, "rank": id.rank,
            "kind": "custom", "systemKey": null, "reference": {"kind": "custom", "id": id.id},
            "eligibleWatchlists": summaries(&l.eligible_watchlists), "eligibleCount": l.eligible_watchlists.len(),
            "configuredWatchlists": summaries(&l.configured_watchlists), "configuredCount": l.configured_watchlists.len(),
        }),
    }
}
