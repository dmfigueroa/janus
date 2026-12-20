use super::{McpCallError, parse::positive_integer, schema::*};
use crate::features::watchlists::{
    WatchlistItem, WatchlistSummary, Watchlists,
    discovery::{
        DiscoveryError, DiscoveryOperation, FindDiscoveryRequest, GetDiscoveryRequest,
        GroupedTitle, ItemPage, ItemResults, SummaryDiscoveryRequest, SummaryPage,
        media_type_strings,
    },
};
use rmcp::model::Tool;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

pub struct Contract {
    pub name: &'static str,
    pub tool: Tool,
    pub accepted: &'static [&'static str],
    operation: DiscoveryOperation,
}

static CONTRACTS: LazyLock<Vec<Contract>> = LazyLock::new(build_contracts);

pub fn contract(name: &str) -> Option<&'static Contract> {
    CONTRACTS.iter().find(|contract| contract.name == name)
}
pub fn contracts() -> &'static [Contract] {
    &CONTRACTS
}

fn build_contracts() -> Vec<Contract> {
    let media = enm(&media_type_strings());
    let non_empty = json!({"type": "string", "minLength": 1});
    let page_size = json!({"type": "integer", "minimum": 1, "maximum": 100});
    let page = json!({"orderBy": enm(&["createdAt", "lastWatched", "lastAdded"]), "order": enm(&["asc", "desc"]), "pageSize": page_size, "cursor": s()});
    let mut search = page.clone();
    search["query"] = non_empty.clone();
    let detail = json!({"watchlistId": pos(), "pageSize": page_size, "cursor": s(), "resultView": enm(&["items", "titles"])});
    let mut find = detail.clone();
    for (key, value) in [
        ("watchlistItemId", pos()),
        ("provider", non_empty.clone()),
        ("providerId", non_empty.clone()),
        ("mediaType", media.clone()),
        ("query", non_empty),
    ] {
        find[key] = value;
    }
    let item = req_obj(json!({
        "id": n(), "watchlistId": n(), "provider": s(), "providerId": s(), "mediaType": media,
        "title": s(), "parent": req_obj(json!({"providerId": ns(), "title": ns()})),
        "episode": ns(), "isWatched": b(),
    }));
    let title = req_obj(
        json!({"provider": s(), "providerId": s(), "mediaType": media, "title": s(), "matchingItemCount": n()}),
    );
    let summary = summary_schema(&media);
    let item_props = json!({"items": arr(item), "titles": arr(title), "nextCursor": s()});
    let summary_page = output(
        json!({"watchlists": arr(summary.clone()), "nextCursor": s()}),
        Some(json!(["watchlists"])),
    );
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
    ]
    .into_iter()
    .map(|(name, title, description, properties, required, out, accepted, operation)| Contract {
        name,
        tool: build_tool(name, title, description, obj(properties, Some(required)), out, read.clone()),
        accepted,
        operation,
    })
    .collect()
}

pub(super) fn summary_schema(media: &Value) -> Value {
    let stored_item = req_obj(json!({
        "id": n(), "watchlistId": n(), "tmdbId": s(), "source": s(), "mediaType": media,
        "title": s(), "parentId": ns(), "parentTitle": ns(), "season": nn(), "episode": ns(),
        "posterPath": ns(), "releaseDate": ns(), "voteAverage": nn(), "runtime": nn(),
        "customRank": nn(), "isWatched": b(), "authors": {"anyOf": [arr(s()), {"type": "null"}]},
        "addedAt": s(),
    }));
    let stats = req_obj(json!({
        "totalItems": n(), "watchedItems": n(), "progress": n(),
        "nextUnwatched": {"anyOf": [stored_item, {"type": "null"}]},
        "coverImage": ns(), "coverMediaType": {"anyOf": [media, {"type": "null"}]},
    }));
    req_obj(json!({
        "id": n(), "name": s(), "description": ns(), "itemOrderMode": enm(&["release", "custom"]),
        "createdAt": s(), "updatedAt": ns(), "lastWatchedAt": ns(), "lastItemAddedAt": ns(),
        "pausedAt": ns(), "stats": stats,
    }))
}

pub(super) async fn call(
    lists: &Watchlists,
    contract: &Contract,
    mut arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    arguments.retain(|key, _| contract.accepted.contains(&key.as_str()));
    if contract.name == "get_watchlist"
        && let Some(value) = arguments.get_mut("watchlistId")
        && let Some(number) = coerced_number(value, false).and_then(serde_json::Number::from_f64)
    {
        *value = Value::Number(number);
    }
    let text = |key| -> Result<Option<String>, McpCallError> {
        arguments
            .get(key)
            .map(|value| {
                value
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| McpCallError::Failure(format!("Invalid {key}.")))
            })
            .transpose()
    };
    let num = |key| -> Result<Option<i64>, McpCallError> {
        arguments
            .get(key)
            .map(|value| {
                positive_integer(value)
                    .ok_or_else(|| McpCallError::Failure(format!("Invalid {key}.")))
            })
            .transpose()
    };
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
        DiscoveryError::InvalidInput(message) => McpCallError::Failure(message),
        DiscoveryError::Database(error) => {
            eprintln!("MCP discovery database error: {error}");
            McpCallError::Failure(
                if operation.is_summary() {
                    "Unable to load watchlists."
                } else {
                    "Unable to load watchlist."
                }
                .into(),
            )
        }
    })
}

/// Only `get_watchlist` coerces its selector (v1's Zod schema used JS `Number`).
fn coerced_number(value: &Value, in_array: bool) -> Option<f64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .map(|n| n as f64)
            .or_else(|| number.as_f64()),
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
    let mut value =
        json!({"watchlists": page.watchlists.iter().map(summary_json).collect::<Vec<_>>()});
    if let Some(cursor) = page.next_cursor {
        value["nextCursor"] = json!(cursor);
    }
    value
}

pub fn item_envelope(page: ItemPage) -> Value {
    let mut value = match page.results() {
        ItemResults::Items(items) => {
            json!({"items": items.iter().map(item_projection).collect::<Vec<_>>()})
        }
        ItemResults::Titles(titles) => {
            json!({"titles": titles.iter().map(title_json).collect::<Vec<_>>()})
        }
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

pub(super) fn summary_json(summary: &WatchlistSummary) -> Value {
    serde_json::to_value(summary).expect("watchlist summary serializes")
}

fn item_projection(item: &WatchlistItem) -> Value {
    json!({
        "id": item.id, "watchlistId": item.watchlist_id, "provider": item.source,
        "providerId": item.tmdb_id, "mediaType": item.media_type.as_str(), "title": item.title,
        "parent": {"providerId": item.parent_id, "title": item.parent_title},
        "episode": item.episode, "isWatched": item.is_watched,
    })
}

fn title_json(title: &GroupedTitle) -> Value {
    json!({
        "provider": title.source, "providerId": title.provider_id,
        "mediaType": title.media_type.as_str(), "title": title.title,
        "matchingItemCount": title.matching_item_count,
    })
}
