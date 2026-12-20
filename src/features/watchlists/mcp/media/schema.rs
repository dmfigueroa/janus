use crate::features::watchlists::mcp::schema::{
    annotations, batch_input, batch_output, build_tool, obj, output,
};
use rmcp::model::Tool;
use serde_json::json;

pub(super) fn search_tool() -> Tool {
    let media_type =
        json!({"type":"string","enum":["movie","tv","game","book","comic","anime","manga"]});
    let hit = json!({
        "type":"object",
        "properties":{
            "provider":{"type":"string","enum":["tmdb","rawg","google_books","comicvine","anilist"]},
            "providerId":{"type":"string"}, "mediaType":media_type, "title":{"type":"string"},
            "releaseDate":{"type":"string"}, "year":{"type":"string"}, "overview":{"type":"string"},
            "posterImage":{"type":["string","null"]}
        },
        "required":["provider","providerId","mediaType","title","posterImage"]
    });
    build_tool(
        "search_media",
        "Search supported media providers",
        "Search TMDB for movies and TV, RAWG for games, Google Books for books, ComicVine for comics, or AniList for anime and manga. Anime and manga search remains unavailable while Janus reviews provider data quality.",
        obj(
            json!({"query":{"type":"string"},"mediaType":media_type,"page":{"type":"integer","minimum":1,"maximum":100,"default":1}}),
            Some(json!(["query", "mediaType"])),
        ),
        output(
            json!({"success":{"type":"boolean"},"code":{"type":"string"},"message":{"type":"string"},"results":{"type":"array","items":hit},"page":{"type":"number"},"totalPages":{"type":"number"},"totalResults":{"type":"number"}}),
            Some(json!(["success"])),
        ),
        annotations(true, false, None),
    )
}

pub(super) fn add_tool() -> Tool {
    let provider =
        json!({"type":"string","enum":["tmdb","rawg","google_books","comicvine","anilist"]});
    build_tool(
        "add_media_to_watchlists",
        "Add provider-backed media to watchlists",
        "Add TMDB movies, TV, or individual episodes; RAWG games; Google Books books; or ComicVine volumes or individual issues by provider ID. Janus fetches canonical provider metadata before persisting each addition. TMDB episode additions require their parent show ID. A ComicVine item copied from read tool results (mediaType \"comic\" with its parent volume) adds that single issue; a \"comic\" addition without a parent adds the whole volume. Anime and manga additions remain unavailable. TV additions expand into episodes, and ComicVine volume additions expand into issues, so they are consequential bulk actions requiring confirmation. Each requested addition is processed independently in input order and returns an ordered result.",
        batch_input(
            "additions",
            json!({
                "type":"object",
                "properties":{
                    "watchlistId":{"type":"number"}, "provider":provider, "providerId":{"type":"string"},
                    "mediaType":{"type":"string","enum":["movie","tv","episode","game","book","comic","comic_issue","anime","manga"]},
                    "parent":{"type":"object","properties":{"providerId":{"type":"string"},"title":{"type":"string"}}},
                    "insertionPosition":{"type":"string","enum":["beginning","end","before","after"]},
                    "referenceItemId":{"type":"integer","minimum":1}
                }
            }),
        ),
        batch_output(&[
            ("watchlistId", json!({"type":"number"})),
            ("provider", provider),
            ("providerId", json!({"type":"string"})),
            (
                "affectedCount",
                json!({"type":"integer","minimum":0,"description":"Number of items added when known, including 0 when an unexpected failure prevents the addition."}),
            ),
        ]),
        annotations(false, false, Some(false)),
    )
}

pub(super) fn custom_tool() -> Tool {
    let media_type = json!({"type":"string","enum":["movie","tv","episode","book","game","comic"]});
    build_tool(
        "add_custom_items_to_watchlists",
        "Add custom watchlist items without a provider source",
        "Add one or more manually described items (movie, episode, TV, book, game, or comic) to watchlists without a provider ID. Janus stores supplied metadata directly and does not fetch canonical metadata. Custom episodes require a series title and episode label. Custom TV items are rejected because TV shows must come from TMDB so Janus can expand them into episodes. Custom-ordered destinations require an explicit insertion position. Each requested addition is processed independently and returns an ordered result.",
        batch_input(
            "items",
            json!({
                "type":"object",
                "properties":{
                    "watchlistId":{"type":"number"}, "title":{"type":"string"}, "mediaType":media_type,
                    "year":{"type":"string"}, "releaseDate":{"type":"string"}, "parentTitle":{"type":"string"},
                    "episode":{"type":"string"},
                    "insertionPosition":{"type":"string","enum":["beginning","end","before","after"]},
                    "referenceItemId":{"type":"integer","minimum":1}
                }
            }),
        ),
        batch_output(&[
            ("watchlistId", json!({"type":"number"})),
            ("mediaType", media_type),
            (
                "affectedCount",
                json!({"type":"integer","minimum":0,"description":"Number of items added when known; omitted when an unexpected failure leaves the count unknown."}),
            ),
        ]),
        annotations(false, false, Some(false)),
    )
}
