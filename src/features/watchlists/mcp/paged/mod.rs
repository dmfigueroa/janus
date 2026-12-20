mod schema;

pub(super) use schema::summary_schema;

use super::McpCallError;
use super::parse::positive_integer;
use crate::features::watchlists::{
    MediaType, WatchlistItem, WatchlistSummary, Watchlists,
    discovery::{
        DiscoveryError, DiscoveryOperation, FindDiscoveryRequest, GetDiscoveryRequest,
        GroupedTitle, ItemPage, ItemResults, SummaryDiscoveryRequest, SummaryPage,
    },
};
use rmcp::model::Tool;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

pub struct Contract {
    pub name: &'static str,
    pub tool: Tool,
    pub accepted: &'static [&'static str],
    pub(super) operation: DiscoveryOperation,
}

static CONTRACTS: LazyLock<Vec<Contract>> = LazyLock::new(schema::build_contracts);

pub fn contract(name: &str) -> Option<&'static Contract> {
    CONTRACTS.iter().find(|contract| contract.name == name)
}

pub fn contracts() -> &'static [Contract] {
    &CONTRACTS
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
    let operation = contract.operation;
    let discovered = match operation {
        DiscoveryOperation::List | DiscoveryOperation::Search => {
            let request = SummaryDiscoveryRequest {
                query: text(&arguments, "query")?,
                order_by: text(&arguments, "orderBy")?,
                order: text(&arguments, "order")?,
                page_size: number(&arguments, "pageSize")?,
                cursor: text(&arguments, "cursor")?,
            };
            lists
                .summaries(operation, request)
                .await
                .map(summary_envelope)
        }
        DiscoveryOperation::Get => {
            let request = GetDiscoveryRequest {
                watchlist_id: number(&arguments, "watchlistId")?,
                page_size: number(&arguments, "pageSize")?,
                cursor: text(&arguments, "cursor")?,
                result_view: text(&arguments, "resultView")?,
            };
            lists.get_page(request).await.map(item_envelope)
        }
        DiscoveryOperation::Find => {
            let request = FindDiscoveryRequest {
                watchlist_id: number(&arguments, "watchlistId")?,
                watchlist_item_id: number(&arguments, "watchlistItemId")?,
                provider: text(&arguments, "provider")?,
                provider_id: text(&arguments, "providerId")?,
                media_type: text(&arguments, "mediaType")?,
                query: text(&arguments, "query")?,
                page_size: number(&arguments, "pageSize")?,
                cursor: text(&arguments, "cursor")?,
                result_view: text(&arguments, "resultView")?,
            };
            lists.find_page(request).await.map(item_envelope)
        }
    };
    discovered.map_err(|error| match error {
        DiscoveryError::InvalidInput(message) => McpCallError::Failure(message),
        DiscoveryError::Database(error) => {
            eprintln!("MCP discovery database error: {error}");
            McpCallError::Failure(if operation.is_summary() {
                "Unable to load watchlists.".into()
            } else {
                "Unable to load watchlist.".into()
            })
        }
    })
}

fn text(arguments: &Map<String, Value>, key: &str) -> Result<Option<String>, McpCallError> {
    arguments
        .get(key)
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| McpCallError::Failure(format!("Invalid {key}.")))
        })
        .transpose()
}

fn number(arguments: &Map<String, Value>, key: &str) -> Result<Option<i64>, McpCallError> {
    arguments
        .get(key)
        .map(|value| {
            positive_integer(value).ok_or_else(|| McpCallError::Failure(format!("Invalid {key}.")))
        })
        .transpose()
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
            let radix = match text.get(..2) {
                Some("0x" | "0X") => Some(16),
                Some("0b" | "0B") => Some(2),
                Some("0o" | "0O") => Some(8),
                _ => None,
            };
            match radix {
                Some(radix) => u64::from_str_radix(&text[2..], radix)
                    .ok()
                    .map(|n| n as f64),
                None => text.parse().ok(),
            }
        }
        Value::Array(values) if values.len() == 1 => coerced_number(&values[0], true),
        _ => None,
    }
}

pub fn summary_envelope(page: SummaryPage) -> Value {
    let mut value =
        json!({ "watchlists": page.watchlists.iter().map(summary_json).collect::<Vec<_>>() });
    if let Some(cursor) = page.next_cursor {
        value["nextCursor"] = json!(cursor);
    }
    value
}

pub fn item_envelope(page: ItemPage) -> Value {
    let mut value = match page.results() {
        ItemResults::Items(items) => {
            json!({ "items": items.iter().map(item_projection).collect::<Vec<_>>() })
        }
        ItemResults::Titles(titles) => {
            json!({ "titles": titles.iter().map(title_json).collect::<Vec<_>>() })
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

pub(in crate::features::watchlists::mcp) fn summary_json(summary: &WatchlistSummary) -> Value {
    let record = &summary.watchlist;
    let stats = &summary.stats;
    json!({
        "id": record.id, "name": record.name, "description": record.description,
        "itemOrderMode": record.item_order_mode.as_str(), "createdAt": record.created_at,
        "updatedAt": record.updated_at, "lastWatchedAt": record.last_watched_at,
        "lastItemAddedAt": record.last_item_added_at, "pausedAt": record.paused_at,
        "stats": {
            "totalItems": stats.total_items, "watchedItems": stats.watched_items,
            "progress": stats.progress,
            "nextUnwatched": stats.next_unwatched.as_ref().map(stored_item_json),
            "coverImage": stats.cover_image,
            "coverMediaType": stats.cover_media_type.map(MediaType::as_str),
        }
    })
}

fn stored_item_json(item: &WatchlistItem) -> Value {
    json!({
        "id": item.id, "tmdbId": item.tmdb_id, "source": item.source,
        "mediaType": item.media_type.as_str(), "title": item.title, "parentId": item.parent_id,
        "parentTitle": item.parent_title, "episode": item.episode, "posterPath": item.poster_path,
        "releaseDate": item.release_date, "addedAt": item.added_at, "watchlistId": item.watchlist_id,
        "season": item.season, "runtime": item.runtime, "customRank": item.custom_rank,
        "voteAverage": item.vote_average, "isWatched": item.is_watched, "authors": item.authors,
    })
}

fn item_projection(item: &WatchlistItem) -> Value {
    json!({
        "id": item.id, "watchlistId": item.watchlist_id, "provider": item.source,
        "providerId": item.tmdb_id, "mediaType": item.media_type.as_str(), "title": item.title,
        "parent": { "providerId": item.parent_id, "title": item.parent_title },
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
