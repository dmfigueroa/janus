use crate::features::watchlists::mcp::{object_schema, output_schema};
use rmcp::model::{Tool, ToolAnnotations};
use serde_json::json;

pub(super) struct SearchContract {
    pub(super) tool: Tool,
}

pub(super) struct AddContract {
    pub(super) tool: Tool,
}

pub(super) fn search_contract() -> SearchContract {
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

pub(super) fn add_contract() -> AddContract {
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

pub(super) fn custom_contract() -> AddContract {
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
