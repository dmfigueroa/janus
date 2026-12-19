//! `search_media` is page-shaped, but its envelope is an offset page with a
//! status, not the cursor page the watchlist read tools return.
//! `add_media_to_watchlists` follows the batch envelope: ordered per-entry
//! results, and a bad entry does not stop the rest.

mod batch_cache;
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
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

#[derive(Clone, Copy)]
pub(super) enum MediaTool {
    Search,
    Add,
    AddCustom,
}

static TOOLS: LazyLock<[(MediaTool, Tool); 3]> = LazyLock::new(|| {
    [
        (MediaTool::Search, schema::search_tool()),
        (MediaTool::Add, schema::add_tool()),
        (MediaTool::AddCustom, schema::custom_tool()),
    ]
});

pub(super) fn tools() -> &'static [(MediaTool, Tool)] {
    &*TOOLS
}

pub fn tool(name: &str) -> Option<Tool> {
    tools()
        .iter()
        .find(|(_, tool)| tool.name == name)
        .map(|(_, tool)| tool.clone())
}

pub(super) async fn call_search(
    providers: &Providers,
    arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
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
    arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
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
    let cached_providers = if additions.len() > 1 {
        Some(batch_cache::wrap_providers_for_batch(providers))
    } else {
        None
    };
    let active_providers = cached_providers.as_ref().unwrap_or(providers);
    let mut results = Vec::with_capacity(additions.len());
    for (index, entry) in additions.iter().enumerate() {
        let identity = identity(entry);
        let outcome = match entry.as_object() {
            Some(entry) => match parse_addition(entry) {
                Ok(addition) => add_provider_media(lists, active_providers, &addition).await,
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
    arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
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
