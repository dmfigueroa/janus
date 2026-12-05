//! MCP adapters for provider search and watchlist addition.
//!
//! `search_media` is page-shaped, but its envelope is an offset page with a
//! status, not the cursor page the watchlist read tools return.
//! `add_media_to_watchlists` follows the batch envelope: ordered per-entry
//! results, and a bad entry does not stop the rest.

mod envelopes;
mod media_comic;
mod payloads;
mod schema;
mod search_json;

use super::super::Watchlists;
use super::super::addition::{add_custom_item, add_provider_media};
use super::McpCallError;
use crate::features::search::{SearchableMediaType, search_media};
use crate::integrations::Providers;
use envelopes::{custom_identity, custom_result_json, identity, result_json, validation_error};
pub use payloads::{parse_addition, parse_custom_addition};
use rmcp::model::Tool;
use schema::{AddContract, SearchContract};
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

const SEARCH_FIELDS: &[&str] = &["query", "mediaType", "page"];
const ADD_FIELDS: &[&str] = &["additions"];
const CUSTOM_FIELDS: &[&str] = &["items"];

static SEARCH: LazyLock<SearchContract> = LazyLock::new(schema::search_contract);
static ADD: LazyLock<AddContract> = LazyLock::new(schema::add_contract);
static ADD_CUSTOM: LazyLock<AddContract> = LazyLock::new(schema::custom_contract);

pub(super) fn tools() -> Vec<Tool> {
    vec![
        SEARCH.tool.clone(),
        ADD.tool.clone(),
        ADD_CUSTOM.tool.clone(),
    ]
}

pub fn tool(name: &str) -> Option<Tool> {
    match name {
        "search_media" => Some(SEARCH.tool.clone()),
        "add_media_to_watchlists" => Some(ADD.tool.clone()),
        "add_custom_items_to_watchlists" => Some(ADD_CUSTOM.tool.clone()),
        _ => None,
    }
}

pub(super) fn is_search(name: &str) -> bool {
    name == "search_media"
}

pub(super) fn is_add(name: &str) -> bool {
    name == "add_media_to_watchlists"
}

pub(super) fn is_add_custom(name: &str) -> bool {
    name == "add_custom_items_to_watchlists"
}

pub(super) async fn call_search(
    providers: &Providers,
    mut arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    arguments.retain(|key, _| SEARCH_FIELDS.contains(&key.as_str()));
    let (query, media_type, page) = parse_search(&arguments).map_err(McpCallError::Failure)?;
    Ok(search_json::outcome_json(
        search_media(providers, &query, media_type, page).await,
    ))
}

fn parse_search(
    arguments: &Map<String, Value>,
) -> Result<(String, SearchableMediaType, i64), String> {
    let Some(query) = arguments.get("query").and_then(Value::as_str) else {
        return Err("Invalid query.".into());
    };
    let Some(media_type) = arguments
        .get("mediaType")
        .and_then(Value::as_str)
        .and_then(SearchableMediaType::parse)
    else {
        return Err("Invalid mediaType.".into());
    };
    let page = match arguments.get("page") {
        None => 1,
        Some(Value::Number(number)) => number
            .as_i64()
            .filter(|page| (1..=100).contains(page))
            .ok_or_else(|| "Invalid page.".to_owned())?,
        Some(_) => return Err("Invalid page.".into()),
    };
    Ok((query.to_owned(), media_type, page))
}

pub(super) async fn call_add(
    lists: &Watchlists,
    providers: &Providers,
    mut arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    arguments.retain(|key, _| ADD_FIELDS.contains(&key.as_str()));
    let additions = arguments
        .get("additions")
        .and_then(Value::as_array)
        .filter(|entries| !entries.is_empty())
        .ok_or_else(|| {
            McpCallError::InvalidRequest("additions must be a non-empty array".into())
        })?;
    if additions.iter().any(|entry| !entry.is_object()) {
        return Err(McpCallError::InvalidRequest(
            "Invalid media addition input".into(),
        ));
    }
    let mut results = Vec::with_capacity(additions.len());
    for (index, entry) in additions.iter().enumerate() {
        let identity = identity(entry);
        let outcome = match entry.as_object() {
            Some(entry) => match parse_addition(entry) {
                Ok(addition) => add_provider_media(lists, providers, &addition).await,
                Err(message) => validation_error(message),
            },
            None => validation_error("Invalid media addition."),
        };
        results.push(result_json(index, &identity, &outcome));
    }
    Ok(json!({ "results": results }))
}

pub(super) async fn call_add_custom(
    lists: &Watchlists,
    mut arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    arguments.retain(|key, _| CUSTOM_FIELDS.contains(&key.as_str()));
    let items = arguments
        .get("items")
        .and_then(Value::as_array)
        .filter(|entries| !entries.is_empty())
        .ok_or_else(|| McpCallError::InvalidRequest("items must be a non-empty array".into()))?;
    let mut results = Vec::with_capacity(items.len());
    for (index, entry) in items.iter().enumerate() {
        let identity = custom_identity(entry);
        let outcome = match entry.as_object() {
            Some(entry) => match parse_custom_addition(entry) {
                Ok(addition) => add_custom_item(lists, &addition).await,
                Err(message) => validation_error(message),
            },
            None => validation_error("Invalid custom item addition."),
        };
        results.push(custom_result_json(index, &identity, &outcome));
    }
    Ok(json!({ "results": results }))
}
