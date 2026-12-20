mod batch_cache;
mod payloads;
mod schema;

use super::super::Watchlists;
use super::super::addition::{
    CustomMediaType, WatchlistWriteResult, WriteFailure, add_custom_item, add_provider_media,
};
use super::McpCallError;
use super::batch::INTERNAL_ERROR_MESSAGE;
use super::parse::non_empty_array;
use crate::features::search::{
    MediaSearchOutcome, SearchableMediaType, UnifiedMedia, search_media,
};
use crate::integrations::Providers;
pub use payloads::{parse_addition, parse_custom_addition};
use rmcp::model::Tool;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

const PROVIDERS: &[&str] = &["tmdb", "rawg", "google_books", "comicvine", "anilist"];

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
    let query = arguments
        .get("query")
        .and_then(Value::as_str)
        .ok_or_else(|| McpCallError::Failure("Invalid query.".into()))?;
    let media_type = arguments
        .get("mediaType")
        .and_then(Value::as_str)
        .and_then(SearchableMediaType::parse)
        .ok_or_else(|| McpCallError::Failure("Invalid mediaType.".into()))?;
    let page = match arguments.get("page") {
        None => 1,
        Some(value) => value
            .as_i64()
            .filter(|page| (1..=100).contains(page))
            .ok_or_else(|| McpCallError::Failure("Invalid page.".into()))?,
    };
    Ok(
        match search_media(providers, query, media_type, page).await {
            MediaSearchOutcome::Results {
                results,
                page,
                total_pages,
                total_results,
            } => json!({
                "success": true,
                "results": results.into_iter().map(hit_json).collect::<Vec<_>>(),
                "page": page, "totalPages": total_pages, "totalResults": total_results,
            }),
            rejected => json!({
                "success": false, "code": rejected.status(), "message": rejected.message().unwrap_or(""),
            }),
        },
    )
}

fn hit_json(hit: UnifiedMedia) -> Value {
    let mut value = json!({
        "provider": hit.provider.as_str(), "providerId": hit.id,
        "mediaType": hit.media_type.as_str(), "title": hit.title, "posterImage": hit.poster,
    });
    for (key, field) in [
        ("releaseDate", hit.release_date),
        ("year", hit.year),
        ("overview", hit.overview),
    ] {
        if let Some(text) = field {
            value[key] = Value::String(text);
        }
    }
    value
}

pub(super) async fn call_add(
    lists: &Watchlists,
    providers: &Providers,
    arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    let additions = non_empty_array(
        &arguments,
        "additions",
        "additions must be a non-empty array",
    )?;
    if additions.iter().any(|entry| !entry.is_object()) {
        return Err(McpCallError::InvalidRequest(
            "Invalid media addition input".into(),
        ));
    }
    let cached = (additions.len() > 1).then(|| batch_cache::wrap_providers_for_batch(providers));
    let active = cached.as_ref().unwrap_or(providers);
    let mut results = Vec::with_capacity(additions.len());
    for (index, entry) in additions.iter().enumerate() {
        let outcome = match entry.as_object().map(parse_addition) {
            Some(Ok(addition)) => add_provider_media(lists, active, &addition).await,
            Some(Err(message)) => {
                WatchlistWriteResult::failed(WriteFailure::ValidationError, message)
            }
            None => WatchlistWriteResult::failed(
                WriteFailure::ValidationError,
                "Invalid media addition.",
            ),
        };
        let mut row = write_row(index, &outcome);
        if let Some(object) = entry.as_object() {
            if let Some(id) = object
                .get("watchlistId")
                .and_then(Value::as_i64)
                .filter(|id| *id > 0)
            {
                row["watchlistId"] = json!(id);
            }
            if let Some(provider) = object
                .get("provider")
                .and_then(Value::as_str)
                .filter(|p| PROVIDERS.contains(p))
            {
                row["provider"] = json!(provider);
            }
            if let Some(provider_id) = object.get("providerId").and_then(Value::as_str) {
                row["providerId"] = json!(provider_id);
            }
        }
        results.push(row);
    }
    Ok(json!({ "results": results }))
}

pub(super) async fn call_add_custom(
    lists: &Watchlists,
    arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    let items = non_empty_array(&arguments, "items", "items must be a non-empty array")?;
    let mut results = Vec::with_capacity(items.len());
    for (index, entry) in items.iter().enumerate() {
        let outcome = match entry.as_object().map(parse_custom_addition) {
            Some(Ok(addition)) => add_custom_item(lists, &addition).await,
            Some(Err(message)) => {
                WatchlistWriteResult::failed(WriteFailure::ValidationError, message)
            }
            None => WatchlistWriteResult::failed(
                WriteFailure::ValidationError,
                "Invalid custom item addition.",
            ),
        };
        let row = if matches!(
            outcome,
            WatchlistWriteResult::Failed {
                code: WriteFailure::InternalError,
                ..
            }
        ) {
            json!({ "index": index, "success": false, "code": "internal_error", "message": INTERNAL_ERROR_MESSAGE })
        } else {
            let mut row = write_row(index, &outcome);
            if let Some(object) = entry.as_object() {
                if let Some(id) = object.get("watchlistId").filter(|value| value.is_number()) {
                    row["watchlistId"] = id.clone();
                }
                if let Some(media) = object
                    .get("mediaType")
                    .and_then(Value::as_str)
                    .and_then(CustomMediaType::parse)
                {
                    row["mediaType"] = json!(media.as_str());
                }
            }
            row
        };
        results.push(row);
    }
    Ok(json!({ "results": results }))
}

fn write_row(index: usize, outcome: &WatchlistWriteResult) -> Value {
    json!({
        "index": index, "success": outcome.success(), "code": outcome.code(),
        "message": outcome.message(), "affectedCount": outcome.affected_count(),
    })
}
