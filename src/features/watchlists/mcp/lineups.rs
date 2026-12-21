use super::*;
use crate::features::lineups::*;
use crate::features::watchlists::{Watchlists, discovery::media_type_strings};
use paged::{summary_json, summary_schema};
use rmcp::model::Tool;
use serde_json::{Map, Value, json};
use std::future::Future;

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

contract_registry!(operation: Op);

fn build_contracts() -> Vec<Contract> {
    let (media, keys) = (enm(&media_type_strings()), enm(&SystemLineupKey::all_as_str()));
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
    let list_out = output(json!({"lineups": arr(lineup.clone())}), Some(json!(["lineups"])));
    let get_out =
        output(json!({"success": b(), "lineup": lineup, "code": s(), "message": s()}), Some(json!(["success"])));
    let batch_o = batch_out(&[("id", n()), ("field", s())]);
    let cmd_out = output(json!({"success": b(), "code": s(), "message": s(), "field": s()}), Some(json!(["success"])));
    let r = |keys: &[&str]| Some(json!(keys));
    [
        ("list_lineups", "List lineups", "List all lineups in configured order.", obj(json!({}), None), list_out, ann(true, false, None), &[][..], Op::List),
        ("get_lineup", "Get lineup", "Read configured and eligible watchlists in a lineup.", obj(json!({"reference": reference}), r(&["reference"])), get_out, ann(true, false, None), &["reference"], Op::Get),
        ("create_lineups", "Create lineups", "Create custom lineups in order.", batch_in("lineups", json!({"type": "object", "properties": {"name": s()}, "required": ["name"]})), batch_o.clone(), ann(false, false, None), &["lineups"], Op::Create),
        ("update_lineups", "Update lineups", "Rename or enable lineups.", batch_in("lineups", json!({"type": "object", "properties": {"reference": reference, "name": s(), "enabled": b()}, "required": ["reference"]})), batch_o.clone(), ann(false, false, None), &["lineups"], Op::Update),
        ("delete_lineups", "Delete lineups", "Delete custom lineups without deleting watchlists.", batch_in("lineups", reference.clone()), batch_o, ann(false, true, None), &["lineups"], Op::Delete),
        ("set_lineup_watchlists", "Set lineup watchlists", "Replace all configured watchlists in a custom lineup.", obj(json!({"reference": reference, "watchlistIds": arr(pos())}), r(&["reference", "watchlistIds"])), cmd_out.clone(), ann(false, true, Some(true)), &["reference", "watchlistIds"], Op::SetWatchlists),
        ("reorder_lineups", "Reorder lineups", "Replace the complete order of all lineups.", obj(json!({"lineups": arr(reference)}), r(&["lineups"])), cmd_out, ann(false, false, Some(true)), &["lineups"], Op::Reorder),
    ].into_iter().map(|(name, title, desc, input, out, a, accepted, operation)| Contract { name, tool: build_tool(name, title, desc, input, out, a), accepted, operation }).collect()
}

pub(super) async fn call(
    lists: &Watchlists,

    contract: &Contract,

    mut arguments: Map<String, Value>,
) -> Result<Value, String> {
    arguments.retain(|key, _| contract.accepted.contains(&key.as_str()));
    let fail = |tool: &'static str, msg: &'static str| {
        move |error| {
            eprintln!("MCP {tool} database error: {error}");
            msg.into()
        }
    };
    match contract.operation {
        Op::List => read_lineups(lists)
            .await
            .map(|l| list_envelope(&l))
            .map_err(fail("list_lineups", "Unable to load lineups.")),
        Op::Get => read_lineup(lists, parse_ref(arguments.get("reference"), "get_lineup")?)
            .await
            .map(|l| get_envelope(l.as_ref()))
            .map_err(fail("get_lineup", "Unable to load lineup.")),
        Op::Create => {
            run_batch("create_lineups", &arguments, |i, e| async move {
                match e.get("name").and_then(Value::as_str) {
                    Some(name) => create_custom_lineup(lists, name).await.map(|id| batch_created_entry(i, id)),
                    None => Ok(batch_invalid_entry(i)),
                }
            })
            .await
        }
        Op::Update => {
            run_batch("update_lineups", &arguments, |i, e| async move {
                let parsed = e.as_object().and_then(|map| {
                    let name = map.get("name").map(|v| v.as_str().map(str::to_owned).ok_or(())).transpose().ok()?;
                    let enabled = map.get("enabled").map(|v| v.as_bool().ok_or(())).transpose().ok()?;
                    Some((parse_ref_value(map.get("reference")?)?, LineupChanges { name, enabled }))
                });
                match parsed {
                    Some((r, changes)) => {
                        update_lineup(lists, r, changes).await.map(|()| batch_success_entry(i, "updated"))
                    }
                    None => Ok(batch_invalid_entry(i)),
                }
            })
            .await
        }
        Op::Delete => {
            run_batch("delete_lineups", &arguments, |i, e| async move {
                match parse_ref_value(e) {
                    Some(r) => delete_lineup(lists, r).await.map(|()| batch_success_entry(i, "deleted")),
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
            Ok(run_cmd("set_lineup_watchlists", set_lineup_watchlists(lists, reference, &ids).await))
        }
        Op::Reorder => {
            let refs =
                parse_list(&arguments, "lineups", parse_ref_value, "reorder_lineups: invalid lineup references.")?;
            Ok(run_cmd("reorder_lineups", reorder_lineups(lists, &refs).await))
        }
    }
}

fn parse_list<T>(
    args: &Map<String, Value>,

    key: &str,

    parse: impl Fn(&Value) -> Option<T>,

    detail: &str,
) -> Result<Vec<T>, String> {
    args.get(key)
        .and_then(Value::as_array)
        .and_then(|items| items.iter().map(parse).collect())
        .ok_or_else(|| format!("Invalid arguments for tool {detail}"))
}

fn parse_ref_value(value: &Value) -> Option<LineupReference> {
    let map = value.as_object()?;
    match map.get("kind")?.as_str()? {
        "system" => SystemLineupKey::parse(map.get("key")?.as_str()?).map(LineupReference::System),
        "custom" => positive_integer(map.get("id")?).map(LineupReference::Custom),
        _ => None,
    }
}

fn parse_ref(value: Option<&Value>, tool: &str) -> Result<LineupReference, String> {
    value.and_then(parse_ref_value).ok_or_else(|| format!("Invalid arguments for tool {tool}: invalid reference."))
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

async fn run_batch<'a, F: Fn(usize, &'a Value) -> Fut, Fut: Future<Output = Result<Value, LineupError>>>(
    tool: &str,

    arguments: &'a Map<String, Value>,

    run_entry: F,
) -> Result<Value, String> {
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
            Err(LineupError::Database(e)) => {
                eprintln!("MCP {tool} database error at index {index}: {e}");
                internal_row(index)
            }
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
    batch_row(index, true, code, "Lineup updated.")
}

pub fn batch_rejection_entry(index: usize, rejection: LineupRejection) -> Value {
    rejection_json(rejection, Some(index))
}

pub fn batch_invalid_entry(index: usize) -> Value {
    batch_row(index, false, "validation_error", "Invalid lineup input.")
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
    let summaries =
        |list: &[crate::features::watchlists::WatchlistSummary]| list.iter().map(summary_json).collect::<Vec<_>>();
    match lineup {
        Lineup::System(l) => json!({
            "id": id.id, "name": id.name, "enabled": id.enabled, "rank": id.rank, "kind": "system", "systemKey": l.system_key,
            "reference": {"kind": "system", "key": l.system_key}, "eligibleWatchlists": summaries(&l.eligible_watchlists), "eligibleCount": l.eligible_watchlists.len(),
        }),
        Lineup::Custom(l) => json!({
            "id": id.id, "name": id.name, "enabled": id.enabled, "rank": id.rank, "kind": "custom", "systemKey": null,
            "reference": {"kind": "custom", "id": id.id}, "eligibleWatchlists": summaries(&l.eligible_watchlists), "eligibleCount": l.eligible_watchlists.len(),
            "configuredWatchlists": summaries(&l.configured_watchlists), "configuredCount": l.configured_watchlists.len(),
        }),
    }
}

pub mod paged {
    use super::super::*;
    use crate::features::watchlists::{
        WatchlistItem, WatchlistSummary, Watchlists,
        discovery::{
            DiscoveryError, DiscoveryOperation, FindDiscoveryRequest, GetDiscoveryRequest, GroupedTitle, ItemPage,
            ItemResults, SummaryDiscoveryRequest, SummaryPage, media_type_strings,
        },
    };
    use rmcp::model::Tool;
    use serde_json::{Map, Value, json};

    contract_registry!(operation: DiscoveryOperation);

    fn build_contracts() -> Vec<Contract> {
        let (media, non_empty, page_size) = (
            enm(&media_type_strings()),
            json!({"type": "string", "minLength": 1}),
            json!({"type": "integer", "minimum": 1, "maximum": 100}),
        );
        let page = json!({"orderBy": enm(&["createdAt", "lastWatched", "lastAdded"]), "order": enm(&["asc", "desc"]), "pageSize": page_size, "cursor": s()});
        let mut search = page.clone();
        search["query"] = non_empty.clone();
        let detail = json!({"watchlistId": pos(), "pageSize": page_size, "cursor": s(), "resultView": enm(&["items", "titles"])});
        let mut find = detail.clone();
        for (k, v) in [
            ("watchlistItemId", pos()),
            ("provider", non_empty.clone()),
            ("providerId", non_empty.clone()),
            ("mediaType", media.clone()),
            ("query", non_empty),
        ] {
            find[k] = v;
        }
        let item = req_obj(
            json!({"id": n(), "watchlistId": n(), "provider": s(), "providerId": s(), "mediaType": media, "title": s(), "parent": req_obj(json!({"providerId": ns(), "title": ns()})), "episode": ns(), "isWatched": b()}),
        );
        let title = req_obj(
            json!({"provider": s(), "providerId": s(), "mediaType": media, "title": s(), "matchingItemCount": n()}),
        );
        let summary = summary_schema(&media);
        let item_props = json!({"items": arr(item), "titles": arr(title), "nextCursor": s()});
        let summary_page =
            output(json!({"watchlists": arr(summary.clone()), "nextCursor": s()}), Some(json!(["watchlists"])));
        let item_page = output(item_props.clone(), None);
        let mut detail_props = item_props;
        detail_props["watchlist"] = summary;
        detail_props["orderToken"] = s();
        let detail_page = output(detail_props, Some(json!(["watchlist"])));
        let read = ann(true, false, None);
        [
            ("list_watchlists", "List watchlists", "List watchlist summaries using Janus's supported sort order.", page, json!([]), summary_page.clone(), &["orderBy", "order", "pageSize", "cursor"][..], DiscoveryOperation::List),
            ("search_watchlists", "Search watchlists", "Find watchlist summaries by a case-insensitive partial name.", search, json!(["query"]), summary_page, &["query", "orderBy", "order", "pageSize", "cursor"], DiscoveryOperation::Search),
            ("get_watchlist", "Get watchlist", r#"Get one watchlist with summary counts and a cursor-paginated result page. Use resultView: "items" | "titles" to choose individual entries or titles that group all episodes from the same TV show and issues from the same series."#, detail, json!(["watchlistId"]), detail_page, &["watchlistId", "pageSize", "cursor", "resultView"], DiscoveryOperation::Get),
            ("find_watchlist_items", "Find watchlist items", r#"Find watchlist items by a Janus watchlist item ID; explicit provider, provider ID, and media type; or case-insensitive title, parent-title, and episode text. Use resultView: "items" | "titles" to choose individual entries or collapsed titles; titles groups all matching episodes from the same TV show, or issues from the same series, into one title result with a matching-item count."#, find, json!(["watchlistId"]), item_page, &["watchlistId", "watchlistItemId", "provider", "providerId", "mediaType", "query", "pageSize", "cursor", "resultView"], DiscoveryOperation::Find),
        ].into_iter().map(|(name, title, desc, props, req, out, accepted, operation)| Contract { name, tool: build_tool(name, title, desc, obj(props, Some(req)), out, read.clone()), accepted, operation }).collect()
    }

    pub(crate) fn summary_schema(media: &Value) -> Value {
        let stored_item = req_obj(json!({
            "id": n(), "watchlistId": n(), "tmdbId": s(), "source": s(), "mediaType": media, "title": s(), "parentId": ns(),
            "parentTitle": ns(), "season": nn(), "episode": ns(), "posterPath": ns(), "releaseDate": ns(), "voteAverage": nn(),
            "runtime": nn(), "customRank": nn(), "isWatched": b(), "authors": {"anyOf": [arr(s()), {"type": "null"}]}, "addedAt": s(),
        }));
        let stats = req_obj(
            json!({"totalItems": n(), "watchedItems": n(), "progress": n(), "nextUnwatched": {"anyOf": [stored_item, {"type": "null"}]}, "coverImage": ns(), "coverMediaType": {"anyOf": [media, {"type": "null"}]}}),
        );
        req_obj(
            json!({"id": n(), "name": s(), "description": ns(), "itemOrderMode": enm(&["release", "custom"]), "createdAt": s(), "updatedAt": ns(), "lastWatchedAt": ns(), "lastItemAddedAt": ns(), "pausedAt": ns(), "stats": stats}),
        )
    }

    pub(crate) async fn call(
        lists: &Watchlists,

        contract: &Contract,

        mut arguments: Map<String, Value>,
    ) -> Result<Value, String> {
        arguments.retain(|key, _| contract.accepted.contains(&key.as_str()));
        if contract.name == "get_watchlist"
            && let Some(value) = arguments.get_mut("watchlistId")
            && let Some(number) = coerced_number(value, false).and_then(serde_json::Number::from_f64)
        {
            *value = Value::Number(number);
        }
        let text = |key| {
            arguments
                .get(key)
                .map(|v| v.as_str().map(str::to_owned).ok_or_else(|| format!("Invalid {key}.")))
                .transpose()
        };
        let num =
            |key| arguments.get(key).map(|v| positive_integer(v).ok_or_else(|| format!("Invalid {key}."))).transpose();
        let operation = contract.operation;
        let discovered = match operation {
            DiscoveryOperation::List | DiscoveryOperation::Search => lists
                .summaries(
                    operation,
                    SummaryDiscoveryRequest {
                        query: text("query")?,
                        order_by: text("orderBy")?,
                        order: text("order")?,
                        page_size: num("pageSize")?,
                        cursor: text("cursor")?,
                    },
                )
                .await
                .map(summary_envelope),
            DiscoveryOperation::Get => lists
                .get_page(GetDiscoveryRequest {
                    watchlist_id: num("watchlistId")?,
                    page_size: num("pageSize")?,
                    cursor: text("cursor")?,
                    result_view: text("resultView")?,
                })
                .await
                .map(item_envelope),
            DiscoveryOperation::Find => lists
                .find_page(FindDiscoveryRequest {
                    watchlist_id: num("watchlistId")?,
                    watchlist_item_id: num("watchlistItemId")?,
                    provider: text("provider")?,
                    provider_id: text("providerId")?,
                    media_type: text("mediaType")?,
                    query: text("query")?,
                    page_size: num("pageSize")?,
                    cursor: text("cursor")?,
                    result_view: text("resultView")?,
                })
                .await
                .map(item_envelope),
        };
        discovered.map_err(|error| match error {
            DiscoveryError::InvalidInput(message) => message,
            DiscoveryError::Database(error) => {
                eprintln!("MCP discovery database error: {error}");
                if operation.is_summary() { "Unable to load watchlists." } else { "Unable to load watchlist." }.into()
            }
        })
    }

    /// Only `get_watchlist` coerces its selector (v1's Zod schema used JS `Number`).
    fn coerced_number(value: &Value, in_array: bool) -> Option<f64> {
        match value {
            Value::Number(n) => n.as_i64().map(|n| n as f64).or_else(|| n.as_f64()),
            Value::Bool(true) if !in_array => Some(1.0),
            Value::String(text) => {
                let text = text.trim();
                match text.get(..2) {
                    Some("0x" | "0X") => u64::from_str_radix(&text[2..], 16).ok().map(|n| n as f64),
                    Some("0b" | "0B") => u64::from_str_radix(&text[2..], 2).ok().map(|n| n as f64),
                    Some("0o" | "0O") => u64::from_str_radix(&text[2..], 8).ok().map(|n| n as f64),
                    _ => text.parse().ok(),
                }
            }
            Value::Array(values) if values.len() == 1 => coerced_number(&values[0], true),
            _ => None,
        }
    }

    pub fn summary_envelope(page: SummaryPage) -> Value {
        let mut value = json!({"watchlists": page.watchlists.iter().map(summary_json).collect::<Vec<_>>()});
        if let Some(cursor) = page.next_cursor {
            value["nextCursor"] = json!(cursor);
        }
        value
    }

    pub fn item_envelope(page: ItemPage) -> Value {
        let mut value = match page.results() {
            ItemResults::Items(items) => json!({"items": items.iter().map(item_projection).collect::<Vec<_>>()}),
            ItemResults::Titles(titles) => json!({"titles": titles.iter().map(title_json).collect::<Vec<_>>()}),
        };
        if let Some(cursor) = page.next_cursor() {
            value["nextCursor"] = json!(cursor);
        }
        if let Some(watchlist) = page.watchlist() {
            value["watchlist"] = summary_json(watchlist);
        }
        if let Some(token) = page.order_token() {
            value["orderToken"] = json!(token);
        }
        value
    }

    pub(crate) fn summary_json(summary: &WatchlistSummary) -> Value {
        serde_json::to_value(summary).expect("watchlist summary serializes")
    }

    fn item_projection(item: &WatchlistItem) -> Value {
        json!({"id": item.id, "watchlistId": item.watchlist_id, "provider": item.source, "providerId": item.tmdb_id, "mediaType": item.media_type.as_str(), "title": item.title, "parent": {"providerId": item.parent_id, "title": item.parent_title}, "episode": item.episode, "isWatched": item.is_watched})
    }

    fn title_json(title: &GroupedTitle) -> Value {
        json!({"provider": title.source, "providerId": title.provider_id, "mediaType": title.media_type.as_str(), "title": title.title, "matchingItemCount": title.matching_item_count})
    }
}
