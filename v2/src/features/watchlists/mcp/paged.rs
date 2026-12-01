//! MCP page contracts: tools whose results are paginated envelopes.

use super::{McpCallError, object_schema, output_schema};
use crate::features::watchlists::{
    MediaType, WatchlistItem, WatchlistRecord, WatchlistStats, WatchlistSummary, Watchlists,
    discovery::{
        DiscoveryError, DiscoveryOperation, FindDiscoveryRequest, GetDiscoveryRequest,
        GroupedTitle, ItemPage, ItemResults, SummaryDiscoveryRequest, SummaryPage,
        media_type_strings,
    },
};
use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{Map, Value, json};
use std::sync::{Arc, LazyLock};

const LIST_FIELDS: &[&str] = &["orderBy", "order", "pageSize", "cursor"];
const SEARCH_FIELDS: &[&str] = &["query", "orderBy", "order", "pageSize", "cursor"];
const GET_FIELDS: &[&str] = &["watchlistId", "pageSize", "cursor", "resultView"];
const FIND_FIELDS: &[&str] = &[
    "watchlistId",
    "watchlistItemId",
    "provider",
    "providerId",
    "mediaType",
    "query",
    "pageSize",
    "cursor",
    "resultView",
];

pub struct Contract {
    pub name: &'static str,
    pub tool: Tool,
    pub accepted: &'static [&'static str],
    operation: DiscoveryOperation,
}

static CONTRACTS: LazyLock<Vec<Contract>> = LazyLock::new(build_contracts);

/// Declarations for every page-shaped tool, in protocol listing order.
pub(super) fn tools() -> Vec<Tool> {
    CONTRACTS
        .iter()
        .map(|contract| contract.tool.clone())
        .collect()
}

pub(super) fn tool(name: &str) -> Option<Tool> {
    contract(name).map(|contract| contract.tool.clone())
}

pub fn contract(name: &str) -> Option<&'static Contract> {
    CONTRACTS.iter().find(|contract| contract.name == name)
}

pub fn contracts() -> &'static [Contract] {
    &CONTRACTS
}

pub(super) async fn call(
    lists: &Watchlists,
    contract: &Contract,
    arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    let operation = contract.operation;
    let arguments = normalize(contract, arguments);
    let discovered = match operation {
        DiscoveryOperation::List | DiscoveryOperation::Search => {
            let request =
                summary_request_from_arguments(&arguments).map_err(McpCallError::Failure)?;
            lists
                .summaries(operation, request)
                .await
                .map(summary_envelope)
        }
        DiscoveryOperation::Get => {
            let request = get_request_from_arguments(&arguments).map_err(McpCallError::Failure)?;
            lists.get_page(request).await.map(item_envelope)
        }
        DiscoveryOperation::Find => {
            let request = find_request_from_arguments(&arguments).map_err(McpCallError::Failure)?;
            lists.find_page(request).await.map(item_envelope)
        }
    };
    discovered.map_err(|error| McpCallError::Failure(message_for(operation, error)))
}

fn message_for(operation: DiscoveryOperation, error: DiscoveryError) -> String {
    match error {
        DiscoveryError::InvalidInput(message) => message,
        DiscoveryError::Database(error) => {
            eprintln!("MCP discovery database error: {error}");
            if operation.is_summary() {
                "Unable to load watchlists.".into()
            } else {
                "Unable to load watchlist.".into()
            }
        }
    }
}

fn build_contracts() -> Vec<Contract> {
    let media = json!({"type":"string","enum": media_type_strings()});
    let page = json!({"orderBy":{"type":"string","enum":["createdAt","lastWatched","lastAdded"]},"order":{"type":"string","enum":["asc","desc"]},"pageSize":{"type":"integer","minimum":1,"maximum":100},"cursor":{"type":"string"}});
    let list = page.clone();
    let mut search = page.clone();
    search["query"] = json!({"type":"string","minLength":1});
    let detail = json!({"watchlistId":{"type":"integer","minimum":1},"pageSize":{"type":"integer","minimum":1,"maximum":100},"cursor":{"type":"string"},"resultView":{"type":"string","enum":["items","titles"]}});
    let mut find = detail.clone();
    find["watchlistItemId"] = json!({"type":"integer","minimum":1});
    find["provider"] = json!({"type":"string","minLength":1});
    find["providerId"] = json!({"type":"string","minLength":1});
    find["mediaType"] = media.clone();
    find["query"] = json!({"type":"string","minLength":1});

    let item = item_schema(&media);
    let title = title_schema(&media);
    let summary = summary_schema(&media);

    let item_properties = json!({"items":{"type":"array","items":item},"titles":{"type":"array","items":title},"nextCursor":{"type":"string"}});
    let summary_page = output_schema(
        json!({"watchlists":{"type":"array","items":summary},"nextCursor":{"type":"string"}}),
        Some(json!(["watchlists"])),
    );
    let item_page = output_schema(item_properties.clone(), None);
    let mut detail_properties = item_properties;
    detail_properties["watchlist"] = summary;
    detail_properties["orderToken"] = json!({"type":"string"});
    let detail_page = output_schema(detail_properties, Some(json!(["watchlist"])));

    vec![
        read_contract(ReadContractSpec {
            name: "list_watchlists",
            title: "List watchlists",
            description: "List watchlist summaries using Janus's supported sort order.",
            properties: list,
            required: json!([]),
            output_schema: summary_page.clone(),
            accepted: LIST_FIELDS,
            operation: DiscoveryOperation::List,
        }),
        read_contract(ReadContractSpec {
            name: "search_watchlists",
            title: "Search watchlists",
            description: "Find watchlist summaries by a case-insensitive partial name.",
            properties: search,
            required: json!(["query"]),
            output_schema: summary_page,
            accepted: SEARCH_FIELDS,
            operation: DiscoveryOperation::Search,
        }),
        read_contract(ReadContractSpec {
            name: "get_watchlist",
            title: "Get watchlist",
            description: r#"Get one watchlist with summary counts and a cursor-paginated result page. Use resultView: "items" | "titles" to choose individual entries or titles that group all episodes from the same TV show and issues from the same series."#,
            properties: detail,
            required: json!(["watchlistId"]),
            output_schema: detail_page,
            accepted: GET_FIELDS,
            operation: DiscoveryOperation::Get,
        }),
        read_contract(ReadContractSpec {
            name: "find_watchlist_items",
            title: "Find watchlist items",
            description: r#"Find watchlist items by a Janus watchlist item ID; explicit provider, provider ID, and media type; or case-insensitive title, parent-title, and episode text. Use resultView: "items" | "titles" to choose individual entries or collapsed titles; titles groups all matching episodes from the same TV show, or issues from the same series, into one title result with a matching-item count."#,
            properties: find,
            required: json!(["watchlistId"]),
            output_schema: item_page,
            accepted: FIND_FIELDS,
            operation: DiscoveryOperation::Find,
        }),
    ]
}

struct ReadContractSpec {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    properties: Value,
    required: Value,
    output_schema: Arc<Map<String, Value>>,
    accepted: &'static [&'static str],
    operation: DiscoveryOperation,
}

fn read_contract(spec: ReadContractSpec) -> Contract {
    let mut tool = Tool::new(
        spec.name,
        spec.description,
        object_schema(spec.properties, spec.required),
    );
    tool.title = Some(spec.title.into());
    tool.output_schema = Some(spec.output_schema);
    tool.annotations = Some(ToolAnnotations::new().read_only(true).destructive(false));
    Contract {
        name: spec.name,
        tool,
        accepted: spec.accepted,
        operation: spec.operation,
    }
}

fn item_schema(media: &Value) -> Value {
    json!({"type":"object","properties":{"id":{"type":"number"},"watchlistId":{"type":"number"},"provider":{"type":"string"},"providerId":{"type":"string"},"mediaType":media,"title":{"type":"string"},"parent":{"type":"object","properties":{"providerId":{"type":["string","null"]},"title":{"type":["string","null"]}},"required":["providerId","title"]},"episode":{"type":["string","null"]},"isWatched":{"type":"boolean"}},"required":["id","watchlistId","provider","providerId","mediaType","title","parent","episode","isWatched"]})
}

fn title_schema(media: &Value) -> Value {
    json!({"type":"object","properties":{"provider":{"type":"string"},"providerId":{"type":"string"},"mediaType":media,"title":{"type":"string"},"matchingItemCount":{"type":"number"}},"required":["provider","providerId","mediaType","title","matchingItemCount"]})
}

fn summary_schema(media: &Value) -> Value {
    let nullable_string = json!({"type":["string","null"]});
    let next_unwatched = stored_watchlist_item_schema(media);
    json!({"type":"object","properties":{"id":{"type":"number"},"name":{"type":"string"},"description":nullable_string,"itemOrderMode":{"type":"string","enum":["release","custom"]},"createdAt":{"type":"string"},"updatedAt":nullable_string,"lastWatchedAt":nullable_string,"lastItemAddedAt":nullable_string,"pausedAt":nullable_string,"stats":{"type":"object","properties":{"totalItems":{"type":"number"},"watchedItems":{"type":"number"},"progress":{"type":"number"},"nextUnwatched":next_unwatched,"coverImage":nullable_string,"coverMediaType":{"anyOf":[media,{"type":"null"}]}},"required":["totalItems","watchedItems","progress","nextUnwatched","coverImage","coverMediaType"]}},"required":["id","name","description","itemOrderMode","createdAt","updatedAt","lastWatchedAt","lastItemAddedAt","pausedAt","stats"]})
}

/// Advertised shape of `stats.nextUnwatched`. Matches v1's
/// `storedWatchlistItemSchema.nullable()` after JSON Schema conversion.
fn stored_watchlist_item_schema(media: &Value) -> Value {
    let nullable_string = json!({"type":["string","null"]});
    let nullable_number = json!({"type":["number","null"]});
    json!({
        "anyOf": [
            {
                "type": "object",
                "properties": {
                    "id": {"type": "number"},
                    "watchlistId": {"type": "number"},
                    "tmdbId": {"type": "string"},
                    "source": {"type": "string"},
                    "mediaType": media,
                    "title": {"type": "string"},
                    "parentId": nullable_string,
                    "parentTitle": nullable_string,
                    "season": nullable_number,
                    "episode": nullable_string,
                    "posterPath": nullable_string,
                    "releaseDate": nullable_string,
                    "voteAverage": nullable_number,
                    "runtime": nullable_number,
                    "customRank": nullable_number,
                    "isWatched": {"type": "boolean"},
                    "authors": {
                        "anyOf": [
                            {"type": "array", "items": {"type": "string"}},
                            {"type": "null"}
                        ]
                    },
                    "addedAt": {"type": "string"}
                },
                "required": [
                    "id",
                    "watchlistId",
                    "tmdbId",
                    "source",
                    "mediaType",
                    "title",
                    "parentId",
                    "parentTitle",
                    "season",
                    "episode",
                    "posterPath",
                    "releaseDate",
                    "voteAverage",
                    "runtime",
                    "customRank",
                    "isWatched",
                    "authors",
                    "addedAt"
                ]
            },
            {"type": "null"}
        ]
    })
}

/// Only `get_watchlist` coerces its selector: v1's Zod schema used JavaScript
/// `Number` there. Other selectors and page sizes accept JSON numbers only.
fn normalize(contract: &Contract, arguments: Map<String, Value>) -> Map<String, Value> {
    let mut arguments = arguments;
    arguments.retain(|key, _| contract.accepted.contains(&key.as_str()));
    if contract.name == "get_watchlist"
        && let Some(value) = arguments.get_mut("watchlistId")
        && let Some(number) = coerced_number(value, false).and_then(serde_json::Number::from_f64)
    {
        *value = Value::Number(number);
    }
    arguments
}

fn coerced_number(value: &Value, in_array: bool) -> Option<f64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .map(|number| number as f64)
            .or_else(|| number.as_f64()),
        Value::Bool(true) if !in_array => Some(1.0),
        Value::String(text) => {
            let text = text.trim();
            let radix = if text.starts_with("0x") || text.starts_with("0X") {
                Some(16)
            } else if text.starts_with("0b") || text.starts_with("0B") {
                Some(2)
            } else if text.starts_with("0o") || text.starts_with("0O") {
                Some(8)
            } else {
                None
            };
            if let Some(radix) = radix {
                u64::from_str_radix(&text[2..], radix)
                    .ok()
                    .map(|number| number as f64)
            } else {
                text.parse().ok()
            }
        }
        Value::Array(values) if values.len() == 1 => coerced_number(&values[0], true),
        _ => None,
    }
}

fn positive_json_integer(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| {
                number.as_f64().and_then(|number| {
                    (number.is_finite()
                        && number.fract() == 0.0
                        && number > 0.0
                        && number < i64::MAX as f64)
                        .then_some(number as i64)
                })
            })
            .filter(|number| *number > 0),
        _ => None,
    }
}

fn argument_text(arguments: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    arguments
        .get(key)
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("Invalid {key}."))
        })
        .transpose()
}

fn argument_number(arguments: &Map<String, Value>, key: &str) -> Result<Option<i64>, String> {
    arguments
        .get(key)
        .map(|value| positive_json_integer(value).ok_or_else(|| format!("Invalid {key}.")))
        .transpose()
}

fn summary_request_from_arguments(
    arguments: &Map<String, Value>,
) -> Result<SummaryDiscoveryRequest, String> {
    Ok(SummaryDiscoveryRequest {
        query: argument_text(arguments, "query")?,
        order_by: argument_text(arguments, "orderBy")?,
        order: argument_text(arguments, "order")?,
        page_size: argument_number(arguments, "pageSize")?,
        cursor: argument_text(arguments, "cursor")?,
    })
}

fn get_request_from_arguments(
    arguments: &Map<String, Value>,
) -> Result<GetDiscoveryRequest, String> {
    Ok(GetDiscoveryRequest {
        watchlist_id: argument_number(arguments, "watchlistId")?,
        page_size: argument_number(arguments, "pageSize")?,
        cursor: argument_text(arguments, "cursor")?,
        result_view: argument_text(arguments, "resultView")?,
    })
}

fn find_request_from_arguments(
    arguments: &Map<String, Value>,
) -> Result<FindDiscoveryRequest, String> {
    Ok(FindDiscoveryRequest {
        watchlist_id: argument_number(arguments, "watchlistId")?,
        watchlist_item_id: argument_number(arguments, "watchlistItemId")?,
        provider: argument_text(arguments, "provider")?,
        provider_id: argument_text(arguments, "providerId")?,
        media_type: argument_text(arguments, "mediaType")?,
        query: argument_text(arguments, "query")?,
        page_size: argument_number(arguments, "pageSize")?,
        cursor: argument_text(arguments, "cursor")?,
        result_view: argument_text(arguments, "resultView")?,
    })
}

pub fn summary_envelope(page: SummaryPage) -> Value {
    let mut value = json!({
        "watchlists": page.watchlists.iter().map(summary_json).collect::<Vec<_>>(),
    });
    if let Some(cursor) = page.next_cursor {
        value["nextCursor"] = json!(cursor);
    }
    value
}

pub fn item_envelope(page: ItemPage) -> Value {
    let mut value = match page.results() {
        ItemResults::Items(items) => json!({
            "items": items.iter().map(item_projection).collect::<Vec<_>>(),
        }),
        ItemResults::Titles(titles) => json!({
            "titles": titles.iter().map(title_json).collect::<Vec<_>>(),
        }),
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

fn stored_item_json(item: &WatchlistItem) -> Value {
    json!({
        "id": item.id,
        "tmdbId": item.tmdb_id,
        "source": item.source,
        "mediaType": item.media_type.as_str(),
        "title": item.title,
        "parentId": item.parent_id,
        "parentTitle": item.parent_title,
        "episode": item.episode,
        "posterPath": item.poster_path,
        "releaseDate": item.release_date,
        "addedAt": item.added_at,
        "watchlistId": item.watchlist_id,
        "season": item.season,
        "runtime": item.runtime,
        "customRank": item.custom_rank,
        "voteAverage": item.vote_average,
        "isWatched": item.is_watched,
        "authors": item.authors,
    })
}

fn item_projection(item: &WatchlistItem) -> Value {
    json!({
        "id": item.id,
        "watchlistId": item.watchlist_id,
        "provider": item.source,
        "providerId": item.tmdb_id,
        "mediaType": item.media_type.as_str(),
        "title": item.title,
        "parent": {"providerId": item.parent_id, "title": item.parent_title},
        "episode": item.episode,
        "isWatched": item.is_watched,
    })
}

fn record_json(record: &WatchlistRecord) -> Value {
    json!({
        "id": record.id,
        "name": record.name,
        "description": record.description,
        "itemOrderMode": record.item_order_mode.as_str(),
        "createdAt": record.created_at,
        "updatedAt": record.updated_at,
        "lastWatchedAt": record.last_watched_at,
        "lastItemAddedAt": record.last_item_added_at,
        "pausedAt": record.paused_at,
    })
}

fn stats_json(stats: &WatchlistStats) -> Value {
    json!({
        "totalItems": stats.total_items,
        "watchedItems": stats.watched_items,
        "progress": stats.progress,
        "nextUnwatched": stats.next_unwatched.as_ref().map(stored_item_json),
        "coverImage": stats.cover_image,
        "coverMediaType": stats.cover_media_type.map(MediaType::as_str),
    })
}

fn summary_json(summary: &WatchlistSummary) -> Value {
    let mut value = record_json(&summary.watchlist);
    value["stats"] = stats_json(&summary.stats);
    value
}

fn title_json(title: &GroupedTitle) -> Value {
    json!({
        "provider": title.source,
        "providerId": title.provider_id,
        "mediaType": title.media_type.as_str(),
        "title": title.title,
        "matchingItemCount": title.matching_item_count,
    })
}
