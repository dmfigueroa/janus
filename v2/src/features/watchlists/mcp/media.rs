//! MCP adapters for provider search and watchlist addition.
//!
//! `search_media` is page-shaped, but its envelope is an offset page with a
//! status, not the cursor page the watchlist read tools return.
//! `add_media_to_watchlists` follows the batch envelope: ordered per-entry
//! results, and a bad entry does not stop the rest.

use super::super::addition::{
    CustomItemAddition, CustomItemKind, CustomMediaType, InsertionIntent, InsertionPosition,
    MediaAddition, ProviderConfig, WatchlistWriteResult, WriteFailure, add_custom_item,
    add_provider_media,
};
use super::super::{ItemTitle, ReleaseDate, Watchlists};
use super::{McpCallError, object_schema, output_schema};
use crate::features::search::{
    MediaSearchOutcome, SearchableMediaType, UnifiedMedia, search_media,
};
use crate::integrations::tmdb::TmdbCatalog;
use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

const SEARCH_FIELDS: &[&str] = &["query", "mediaType", "page"];

struct SearchContract {
    tool: Tool,
}

static SEARCH: LazyLock<SearchContract> = LazyLock::new(search_contract);

const ADD_FIELDS: &[&str] = &["additions"];
const CUSTOM_FIELDS: &[&str] = &["items"];
const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;
const PROVIDERS: &[&str] = &["tmdb", "rawg", "google_books", "comicvine", "anilist"];

struct AddContract {
    tool: Tool,
}

static ADD: LazyLock<AddContract> = LazyLock::new(add_contract);
static ADD_CUSTOM: LazyLock<AddContract> = LazyLock::new(custom_contract);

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
    catalog: &dyn TmdbCatalog,
    mut arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    arguments.retain(|key, _| SEARCH_FIELDS.contains(&key.as_str()));
    let (query, media_type, page) = parse_search(&arguments).map_err(McpCallError::Failure)?;
    Ok(outcome_json(
        search_media(catalog, &query, media_type, page).await,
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

fn outcome_json(outcome: MediaSearchOutcome) -> Value {
    match outcome {
        MediaSearchOutcome::Results {
            results,
            page,
            total_pages,
            total_results,
        } => json!({
            "success": true,
            "results": results.into_iter().map(hit_json).collect::<Vec<_>>(),
            "page": page,
            "totalPages": total_pages,
            "totalResults": total_results,
        }),
        rejected => json!({
            "success": false,
            "code": rejected.status(),
            "message": rejected.message().unwrap_or(""),
        }),
    }
}

fn hit_json(hit: UnifiedMedia) -> Value {
    let mut value = json!({
        "provider": hit.provider.as_str(),
        "providerId": hit.id,
        "mediaType": hit.media_type.as_str(),
        "title": hit.title,
        "posterImage": hit.poster,
    });
    if let Some(release_date) = hit.release_date {
        value["releaseDate"] = Value::String(release_date);
    }
    if let Some(year) = hit.year {
        value["year"] = Value::String(year);
    }
    if let Some(overview) = hit.overview {
        value["overview"] = Value::String(overview);
    }
    value
}

pub(super) async fn call_add(
    lists: &Watchlists,
    catalog: &dyn TmdbCatalog,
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
    let config = ProviderConfig::from_env();
    let mut results = Vec::with_capacity(additions.len());
    for (index, entry) in additions.iter().enumerate() {
        let identity = identity(entry);
        let outcome = match entry.as_object() {
            Some(entry) => match parse_addition(entry) {
                Ok(addition) => add_provider_media(lists, catalog, &config, &addition).await,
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

fn search_contract() -> SearchContract {
    let media_type = json!({
        "type": "string",
        "enum": ["movie", "tv", "game", "book", "comic", "anime", "manga"]
    });
    let hit = json!({
        "type": "object",
        "properties": {
            "provider": {"type": "string", "enum": ["tmdb", "rawg", "google_books", "comicvine", "anilist"]},
            "providerId": {"type": "string"},
            "mediaType": media_type,
            "title": {"type": "string"},
            "releaseDate": {"type": "string"},
            "year": {"type": "string"},
            "overview": {"type": "string"},
            "posterImage": {"type": ["string", "null"]}
        },
        "required": ["provider", "providerId", "mediaType", "title", "posterImage"]
    });
    let mut tool = Tool::new(
        "search_media",
        "Search supported media providers",
        object_schema(
            json!({
                "query": {"type": "string"},
                "mediaType": {"type": "string", "enum": ["movie", "tv", "game", "book", "comic", "anime", "manga"]},
                "page": {"type": "integer", "minimum": 1, "maximum": 100, "default": 1}
            }),
            json!(["query", "mediaType"]),
        ),
    );
    tool.title = Some("Search supported media providers".into());
    tool.description = Some(
        "Search TMDB for movies and TV, RAWG for games, Google Books for books, ComicVine for comics, or AniList for anime and manga. Anime and manga search remains unavailable while Janus reviews provider data quality."
            .into(),
    );
    tool.output_schema = Some(output_schema(
        json!({
            "success": {"type": "boolean"},
            "code": {"type": "string"},
            "message": {"type": "string"},
            "results": {"type": "array", "items": hit},
            "page": {"type": "number"},
            "totalPages": {"type": "number"},
            "totalResults": {"type": "number"}
        }),
        Some(json!(["success"])),
    ));
    tool.annotations = Some(ToolAnnotations::new().read_only(true).destructive(false));
    SearchContract { tool }
}

fn add_contract() -> AddContract {
    // Match v1 Zod → JSON Schema: watchlistId is `z.number()` (type number);
    // referenceItemId is `z.number().int().positive()` (integer, minimum 1).
    let entry = json!({
        "type": "object",
        "properties": {
            "watchlistId": {"type": "number"},
            "provider": {"type": "string", "enum": ["tmdb", "rawg", "google_books", "comicvine", "anilist"]},
            "providerId": {"type": "string"},
            "mediaType": {
                "type": "string",
                "enum": ["movie", "tv", "episode", "game", "book", "comic", "comic_issue", "anime", "manga"]
            },
            "parent": {
                "type": "object",
                "properties": {
                    "providerId": {"type": "string"},
                    "title": {"type": "string"}
                }
            },
            "insertionPosition": {"type": "string", "enum": ["beginning", "end", "before", "after"]},
            "referenceItemId": {"type": "integer", "minimum": 1}
        }
    });
    let mut tool = Tool::new(
        "add_media_to_watchlists",
        "Add provider-backed media to watchlists",
        object_schema(
            json!({
                "additions": {"type": "array", "minItems": 1, "items": entry}
            }),
            json!(["additions"]),
        ),
    );
    tool.title = Some("Add provider-backed media to watchlists".into());
    tool.description = Some(
        "Add TMDB movies, TV, or individual episodes; RAWG games; Google Books books; or ComicVine volumes or individual issues by provider ID. Janus fetches canonical provider metadata before persisting each addition. TMDB episode additions require their parent show ID. A ComicVine item copied from read tool results (mediaType \"comic\" with its parent volume) adds that single issue; a \"comic\" addition without a parent adds the whole volume. Anime and manga additions remain unavailable. TV additions expand into episodes, and ComicVine volume additions expand into issues, so they are consequential bulk actions requiring confirmation. Each requested addition is processed independently in input order and returns an ordered result."
            .into(),
    );
    tool.output_schema = Some(output_schema(
        json!({
            "results": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "index": {"type": "integer", "minimum": 0},
                        "success": {"type": "boolean"},
                        "code": {"type": "string"},
                        "message": {"type": "string"},
                        "watchlistId": {"type": "number"},
                        "provider": {"type": "string", "enum": ["tmdb", "rawg", "google_books", "comicvine", "anilist"]},
                        "providerId": {"type": "string"},
                        "affectedCount": {
                            "type": "integer",
                            "minimum": 0,
                            "description": "Number of items added when known, including 0 when an unexpected failure prevents the addition."
                        }
                    },
                    "required": ["index", "success", "code", "message"]
                }
            }
        }),
        Some(json!(["results"])),
    ));
    tool.annotations = Some(
        ToolAnnotations::new()
            .read_only(false)
            .destructive(false)
            .idempotent(false),
    );
    AddContract { tool }
}

fn custom_contract() -> AddContract {
    let media_type = json!({
        "type": "string",
        "enum": ["movie", "tv", "episode", "book", "game", "comic"]
    });
    let entry = json!({
        "type": "object",
        "properties": {
            "watchlistId": {"type": "number"},
            "title": {"type": "string"},
            "mediaType": media_type,
            "year": {"type": "string"},
            "releaseDate": {"type": "string"},
            "parentTitle": {"type": "string"},
            "episode": {"type": "string"},
            "insertionPosition": {"type": "string", "enum": ["beginning", "end", "before", "after"]},
            "referenceItemId": {"type": "integer", "minimum": 1}
        }
    });
    let mut tool = Tool::new(
        "add_custom_items_to_watchlists",
        "Add custom watchlist items without a provider source",
        object_schema(
            json!({
                "items": {"type": "array", "minItems": 1, "items": entry}
            }),
            json!(["items"]),
        ),
    );
    tool.title = Some("Add custom watchlist items without a provider source".into());
    tool.description = Some(
        "Add one or more manually described items (movie, episode, TV, book, game, or comic) to watchlists without a provider ID. Janus stores supplied metadata directly and does not fetch canonical metadata. Custom episodes require a series title and episode label. Custom TV items are rejected because TV shows must come from TMDB so Janus can expand them into episodes. Custom-ordered destinations require an explicit insertion position. Each requested addition is processed independently and returns an ordered result."
            .into(),
    );
    tool.output_schema = Some(output_schema(
        json!({
            "results": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "index": {"type": "integer", "minimum": 0},
                        "success": {"type": "boolean"},
                        "code": {"type": "string"},
                        "message": {"type": "string"},
                        "watchlistId": {"type": "number"},
                        "mediaType": media_type,
                        "affectedCount": {
                            "type": "integer",
                            "minimum": 0,
                            "description": "Number of items added when known; omitted when an unexpected failure leaves the count unknown."
                        }
                    },
                    "required": ["index", "success", "code", "message"]
                }
            }
        }),
        Some(json!(["results"])),
    ));
    tool.annotations = Some(
        ToolAnnotations::new()
            .read_only(false)
            .destructive(false)
            .idempotent(false),
    );
    AddContract { tool }
}

struct Identity {
    watchlist_id: Option<i64>,
    provider: Option<String>,
    provider_id: Option<String>,
}

fn identity(entry: &Value) -> Identity {
    let object = entry.as_object();
    Identity {
        watchlist_id: object.and_then(|entry| positive_int(entry.get("watchlistId"))),
        provider: object
            .and_then(|entry| entry.get("provider"))
            .and_then(Value::as_str)
            .filter(|provider| PROVIDERS.contains(provider))
            .map(str::to_owned),
        provider_id: object
            .and_then(|entry| entry.get("providerId"))
            .and_then(Value::as_str)
            .map(str::to_owned),
    }
}

fn result_json(index: usize, identity: &Identity, outcome: &WatchlistWriteResult) -> Value {
    let mut value = json!({
        "index": index,
        "success": outcome.success(),
        "code": outcome.code(),
        "message": outcome.message(),
        "affectedCount": outcome.affected_count(),
    });
    if let Some(watchlist_id) = identity.watchlist_id {
        value["watchlistId"] = json!(watchlist_id);
    }
    if let Some(provider) = &identity.provider {
        value["provider"] = json!(provider);
    }
    if let Some(provider_id) = &identity.provider_id {
        value["providerId"] = json!(provider_id);
    }
    value
}

fn validation_error(message: impl Into<String>) -> WatchlistWriteResult {
    WatchlistWriteResult::failed(WriteFailure::ValidationError, message)
}

pub fn parse_addition(entry: &Map<String, Value>) -> Result<MediaAddition, String> {
    let watchlist_id = positive_int(entry.get("watchlistId")).ok_or("Invalid media addition.")?;
    let provider = entry
        .get("provider")
        .and_then(Value::as_str)
        .ok_or("Invalid media addition.")?;
    let provider_id = entry
        .get("providerId")
        .and_then(Value::as_str)
        .ok_or("Invalid media addition.")?;
    let media_type = entry
        .get("mediaType")
        .and_then(Value::as_str)
        .ok_or("Invalid media addition.")?;
    let addition = match (provider, media_type) {
        ("tmdb", "movie") => MediaAddition::Movie {
            watchlist_id,
            tmdb_id: tmdb_numeric_id(provider_id)?,
            insertion: InsertionIntent {
                position: None,
                reference_item_id: None,
            },
        },
        ("tmdb", "tv") => MediaAddition::Television {
            watchlist_id,
            show_id: tmdb_numeric_id(provider_id)?,
            title: String::new(),
            insertion: InsertionIntent {
                position: None,
                reference_item_id: None,
            },
        },
        ("tmdb", "episode") => {
            let (show_id, show_title) = parent_show(entry)?;
            MediaAddition::Episode {
                watchlist_id,
                episode_id: tmdb_numeric_id(provider_id)?,
                show_id,
                show_title,
                insertion: InsertionIntent {
                    position: None,
                    reference_item_id: None,
                },
            }
        }
        ("rawg", "game") => {
            required_provider_id(provider_id)?;
            MediaAddition::Game {
                watchlist_id,
                insertion: empty_insertion(),
            }
        }
        ("google_books", "book") => {
            required_provider_id(provider_id)?;
            MediaAddition::Book {
                watchlist_id,
                insertion: empty_insertion(),
            }
        }
        ("comicvine", "comic" | "comic_issue") => {
            required_provider_id(provider_id)?;
            MediaAddition::Comic {
                watchlist_id,
                insertion: empty_insertion(),
            }
        }
        ("anilist", "anime" | "manga") => {
            required_provider_id(provider_id)?;
            MediaAddition::Deprecated {
                watchlist_id,
                insertion: empty_insertion(),
            }
        }
        _ => return Err("Invalid media addition.".into()),
    };
    let insertion = insertion_intent(entry)?;
    Ok(with_insertion(addition, insertion))
}

fn empty_insertion() -> InsertionIntent {
    InsertionIntent {
        position: None,
        reference_item_id: None,
    }
}

fn with_insertion(addition: MediaAddition, insertion: InsertionIntent) -> MediaAddition {
    match addition {
        MediaAddition::Movie {
            watchlist_id,
            tmdb_id,
            ..
        } => MediaAddition::Movie {
            watchlist_id,
            tmdb_id,
            insertion,
        },
        MediaAddition::Television {
            watchlist_id,
            show_id,
            title,
            ..
        } => MediaAddition::Television {
            watchlist_id,
            show_id,
            title,
            insertion,
        },
        MediaAddition::Episode {
            watchlist_id,
            episode_id,
            show_id,
            show_title,
            ..
        } => MediaAddition::Episode {
            watchlist_id,
            episode_id,
            show_id,
            show_title,
            insertion,
        },
        MediaAddition::Game { watchlist_id, .. } => MediaAddition::Game {
            watchlist_id,
            insertion,
        },
        MediaAddition::Book { watchlist_id, .. } => MediaAddition::Book {
            watchlist_id,
            insertion,
        },
        MediaAddition::Comic { watchlist_id, .. } => MediaAddition::Comic {
            watchlist_id,
            insertion,
        },
        MediaAddition::Deprecated { watchlist_id, .. } => MediaAddition::Deprecated {
            watchlist_id,
            insertion,
        },
    }
}

fn insertion_intent(entry: &Map<String, Value>) -> Result<InsertionIntent, String> {
    let position = match entry.get("insertionPosition") {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) => Some(
            InsertionPosition::parse(value).ok_or_else(|| "Invalid media addition.".to_owned())?,
        ),
        Some(_) => return Err("Invalid media addition.".into()),
    };
    let reference_item_id = match entry.get("referenceItemId") {
        None | Some(Value::Null) => None,
        Some(value) => Some(positive_int(Some(value)).ok_or("Invalid media addition.")?),
    };
    if position.is_some_and(InsertionPosition::is_anchor) && reference_item_id.is_none() {
        return Err(
            "referenceItemId is required when insertionPosition is before or after.".into(),
        );
    }
    if !position.is_some_and(InsertionPosition::is_anchor) && reference_item_id.is_some() {
        return Err(
            "referenceItemId may only be set when insertionPosition is before or after.".into(),
        );
    }
    Ok(InsertionIntent {
        position,
        reference_item_id,
    })
}

fn required_provider_id(provider_id: &str) -> Result<(), String> {
    if provider_id.trim().is_empty() {
        Err("Provider ID is required.".into())
    } else {
        Ok(())
    }
}

fn tmdb_numeric_id(provider_id: &str) -> Result<u64, String> {
    if provider_id.is_empty() || !provider_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("Provider ID must be a TMDB numeric ID.".into());
    }
    provider_id
        .parse()
        .map_err(|_| "Provider ID must be a TMDB numeric ID.".to_owned())
}

fn parent_show(entry: &Map<String, Value>) -> Result<(u64, Option<String>), String> {
    let parent = entry.get("parent").and_then(Value::as_object);
    let Some(provider_id) = parent
        .and_then(|parent| parent.get("providerId"))
        .and_then(Value::as_str)
    else {
        return Err("Parent provider ID must be a TMDB numeric ID.".into());
    };
    let trimmed = provider_id.trim();
    let numeric = trimmed.strip_prefix("tmdb:").unwrap_or(trimmed);
    if numeric.is_empty() || !numeric.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("Parent provider ID must be a TMDB numeric ID.".into());
    }
    let show_id: u64 = numeric
        .parse()
        .map_err(|_| "Parent provider ID must be a positive safe integer.".to_owned())?;
    if show_id == 0 || show_id > MAX_SAFE_INTEGER {
        return Err("Parent provider ID must be a positive safe integer.".into());
    }
    let title = parent
        .and_then(|parent| parent.get("title"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(str::to_owned);
    Ok((show_id, title))
}

fn positive_int(value: Option<&Value>) -> Option<i64> {
    let number = value?.as_i64()?;
    (number > 0).then_some(number)
}

struct CustomIdentity {
    watchlist_id: Option<Value>,
    media_type: Option<CustomMediaType>,
}

fn custom_identity(entry: &Value) -> CustomIdentity {
    let object = entry.as_object();
    CustomIdentity {
        watchlist_id: object
            .and_then(|entry| entry.get("watchlistId"))
            .filter(|value| value.is_number())
            .cloned(),
        media_type: object
            .and_then(|entry| entry.get("mediaType"))
            .and_then(Value::as_str)
            .and_then(CustomMediaType::parse),
    }
}

fn custom_result_json(
    index: usize,
    identity: &CustomIdentity,
    outcome: &WatchlistWriteResult,
) -> Value {
    if matches!(
        outcome,
        WatchlistWriteResult::Failed {
            code: WriteFailure::InternalError,
            ..
        }
    ) {
        return json!({
            "index": index,
            "success": false,
            "code": "internal_error",
            "message": "The operation failed unexpectedly. Verify its state before retrying.",
        });
    }
    let mut value = json!({
        "index": index,
        "success": outcome.success(),
        "code": outcome.code(),
        "message": outcome.message(),
        "affectedCount": outcome.affected_count(),
    });
    if let Some(watchlist_id) = &identity.watchlist_id {
        value["watchlistId"] = watchlist_id.clone();
    }
    if let Some(media_type) = identity.media_type {
        value["mediaType"] = json!(media_type.as_str());
    }
    value
}

pub fn parse_custom_addition(entry: &Map<String, Value>) -> Result<CustomItemAddition, String> {
    let watchlist_id =
        positive_int(entry.get("watchlistId")).ok_or("Invalid custom item addition.")?;
    let raw_title = entry
        .get("title")
        .and_then(Value::as_str)
        .ok_or("Invalid custom item addition.")?;
    let title = ItemTitle::parse(raw_title).map_err(|error| error.message().to_owned())?;
    let media_type = entry
        .get("mediaType")
        .and_then(Value::as_str)
        .and_then(CustomMediaType::parse)
        .ok_or("Invalid custom item addition.")?;
    let year = optional_release_date(entry, "year")?;
    let release_date = optional_release_date(entry, "releaseDate")?;
    let parent_title = optional_non_empty(entry, "parentTitle", "Series title is required.")?;
    let episode = optional_non_empty(entry, "episode", "Episode label is required.")?;
    let insertion = insertion_intent_with_message(entry, "Invalid custom item addition.")?;
    let kind = match media_type {
        CustomMediaType::Movie => CustomItemKind::Movie,
        CustomMediaType::Book => CustomItemKind::Book,
        CustomMediaType::Game => CustomItemKind::Game,
        CustomMediaType::Comic => CustomItemKind::Comic,
        CustomMediaType::Tv => CustomItemKind::UnsupportedTelevision,
        CustomMediaType::Episode => CustomItemKind::Episode {
            parent_title: parent_title.ok_or("Series title is required.")?,
            episode: episode.ok_or("Episode label is required.")?,
        },
    };
    Ok(CustomItemAddition {
        watchlist_id,
        title,
        kind,
        release_date: release_date.or(year),
        draft_id: None,
        insertion,
    })
}

fn optional_release_date(
    entry: &Map<String, Value>,
    key: &str,
) -> Result<Option<ReleaseDate>, String> {
    let Some(value) = entry.get(key) else {
        return Ok(None);
    };
    let text = value.as_str().ok_or("Invalid custom item addition.")?;
    ReleaseDate::parse(text)
        .map(Some)
        .map_err(|error| error.message().to_owned())
}

fn optional_non_empty(
    entry: &Map<String, Value>,
    key: &str,
    empty_message: &str,
) -> Result<Option<String>, String> {
    let Some(value) = entry.get(key) else {
        return Ok(None);
    };
    let text = value.as_str().ok_or("Invalid custom item addition.")?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(empty_message.to_owned());
    }
    Ok(Some(trimmed.to_owned()))
}

fn insertion_intent_with_message(
    entry: &Map<String, Value>,
    invalid_message: &str,
) -> Result<InsertionIntent, String> {
    let position = match entry.get("insertionPosition") {
        None => None,
        Some(Value::String(value)) => {
            Some(InsertionPosition::parse(value).ok_or_else(|| invalid_message.to_owned())?)
        }
        Some(_) => return Err(invalid_message.to_owned()),
    };
    let reference_item_id = match entry.get("referenceItemId") {
        None => None,
        Some(value) => Some(positive_int(Some(value)).ok_or(invalid_message)?),
    };
    if position.is_some_and(InsertionPosition::is_anchor) && reference_item_id.is_none() {
        return Err(
            "referenceItemId is required when insertionPosition is before or after.".into(),
        );
    }
    if !position.is_some_and(InsertionPosition::is_anchor) && reference_item_id.is_some() {
        return Err(
            "referenceItemId may only be set when insertionPosition is before or after.".into(),
        );
    }
    Ok(InsertionIntent {
        position,
        reference_item_id,
    })
}
