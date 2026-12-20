mod batch_cache;
mod payloads;

use super::{McpCallError, batch::INTERNAL_ERROR_MESSAGE, parse::non_empty_array, schema::*};
use crate::features::search::{
    MediaSearchOutcome, SearchableMediaType, UnifiedMedia, search_media,
};
use crate::features::watchlists::{
    Watchlists,
    addition::{
        CustomMediaType, WatchlistWriteResult, WriteFailure, add_custom_item, add_provider_media,
    },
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
    let provider = enm(PROVIDERS);
    let search_media_t = enm(&["movie", "tv", "game", "book", "comic", "anime", "manga"]);
    let custom_media_t = enm(&["movie", "tv", "episode", "book", "game", "comic"]);
    let pos_enum = enm(&["beginning", "end", "before", "after"]);
    let hit = json!({"type": "object", "properties": {"provider": provider, "providerId": s(), "mediaType": search_media_t, "title": s(), "releaseDate": s(), "year": s(), "overview": s(), "posterImage": ns()}, "required": ["provider", "providerId", "mediaType", "title", "posterImage"]});
    let search = build_tool(
        "search_media",
        "Search supported media providers",
        "Search TMDB for movies and TV, RAWG for games, Google Books for books, ComicVine for comics, or AniList for anime and manga. Anime and manga search remains unavailable while Janus reviews provider data quality.",
        obj(
            json!({"query": s(), "mediaType": search_media_t, "page": {"type": "integer", "minimum": 1, "maximum": 100, "default": 1}}),
            Some(json!(["query", "mediaType"])),
        ),
        output(
            json!({"success": b(), "code": s(), "message": s(), "results": arr(hit), "page": n(), "totalPages": n(), "totalResults": n()}),
            Some(json!(["success"])),
        ),
        ann(true, false, None),
    );
    let add = build_tool(
        "add_media_to_watchlists",
        "Add provider-backed media to watchlists",
        "Add TMDB movies, TV, or individual episodes; RAWG games; Google Books books; or ComicVine volumes or individual issues by provider ID. Janus fetches canonical provider metadata before persisting each addition. TMDB episode additions require their parent show ID. A ComicVine item copied from read tool results (mediaType \"comic\" with its parent volume) adds that single issue; a \"comic\" addition without a parent adds the whole volume. Anime and manga additions remain unavailable. TV additions expand into episodes, and ComicVine volume additions expand into issues, so they are consequential bulk actions requiring confirmation. Each requested addition is processed independently in input order and returns an ordered result.",
        batch_in(
            "additions",
            json!({"type": "object", "properties": {"watchlistId": n(), "provider": provider, "providerId": s(), "mediaType": enm(&["movie", "tv", "episode", "game", "book", "comic", "comic_issue", "anime", "manga"]), "parent": {"type": "object", "properties": {"providerId": s(), "title": s()}}, "insertionPosition": pos_enum, "referenceItemId": pos()}}),
        ),
        batch_out(&[
            ("watchlistId", n()),
            ("provider", provider),
            ("providerId", s()),
            (
                "affectedCount",
                json!({"type": "integer", "minimum": 0, "description": "Number of items added when known, including 0 when an unexpected failure prevents the addition."}),
            ),
        ]),
        ann(false, false, Some(false)),
    );
    let custom = build_tool(
        "add_custom_items_to_watchlists",
        "Add custom watchlist items without a provider source",
        "Add one or more manually described items (movie, episode, TV, book, game, or comic) to watchlists without a provider ID. Janus stores supplied metadata directly and does not fetch canonical metadata. Custom episodes require a series title and episode label. Custom TV items are rejected because TV shows must come from TMDB so Janus can expand them into episodes. Custom-ordered destinations require an explicit insertion position. Each requested addition is processed independently and returns an ordered result.",
        batch_in(
            "items",
            json!({"type": "object", "properties": {"watchlistId": n(), "title": s(), "mediaType": custom_media_t, "year": s(), "releaseDate": s(), "parentTitle": s(), "episode": s(), "insertionPosition": pos_enum, "referenceItemId": pos()}}),
        ),
        batch_out(&[
            ("watchlistId", n()),
            ("mediaType", custom_media_t),
            (
                "affectedCount",
                json!({"type": "integer", "minimum": 0, "description": "Number of items added when known; omitted when an unexpected failure leaves the count unknown."}),
            ),
        ]),
        ann(false, false, Some(false)),
    );
    [
        (MediaTool::Search, search),
        (MediaTool::Add, add),
        (MediaTool::AddCustom, custom),
    ]
});

pub(super) fn tools() -> &'static [(MediaTool, Tool)] {
    &*TOOLS
}
pub fn tool(name: &str) -> Option<Tool> {
    tools()
        .iter()
        .find(|(_, t)| t.name == name)
        .map(|(_, t)| t.clone())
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
            .filter(|p| (1..=100).contains(p))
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
                "success": true, "results": results.into_iter().map(hit_json).collect::<Vec<_>>(),
                "page": page, "totalPages": total_pages, "totalResults": total_results,
            }),
            rejected => {
                json!({"success": false, "code": rejected.status(), "message": rejected.message().unwrap_or("")})
            }
        },
    )
}

fn hit_json(hit: UnifiedMedia) -> Value {
    let mut value = json!({"provider": hit.provider.as_str(), "providerId": hit.id, "mediaType": hit.media_type.as_str(), "title": hit.title, "posterImage": hit.poster});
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
    Ok(json!({"results": results}))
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
            json!({"index": index, "success": false, "code": "internal_error", "message": INTERNAL_ERROR_MESSAGE})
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
    Ok(json!({"results": results}))
}

fn write_row(index: usize, outcome: &WatchlistWriteResult) -> Value {
    json!({"index": index, "success": outcome.success(), "code": outcome.code(), "message": outcome.message(), "affectedCount": outcome.affected_count()})
}
