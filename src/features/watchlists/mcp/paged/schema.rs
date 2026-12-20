use super::Contract;
use crate::features::watchlists::discovery::{DiscoveryOperation, media_type_strings};
use crate::features::watchlists::mcp::schema::{
    annotations, build_tool, obj, obj_all_required, output,
};
use serde_json::{Value, json};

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

pub(super) fn build_contracts() -> Vec<Contract> {
    let media = json!({"type":"string","enum": media_type_strings()});
    let page = json!({"orderBy":{"type":"string","enum":["createdAt","lastWatched","lastAdded"]},"order":{"type":"string","enum":["asc","desc"]},"pageSize":{"type":"integer","minimum":1,"maximum":100},"cursor":{"type":"string"}});
    let mut search = page.clone();
    search["query"] = json!({"type":"string","minLength":1});
    let detail = json!({"watchlistId":{"type":"integer","minimum":1},"pageSize":{"type":"integer","minimum":1,"maximum":100},"cursor":{"type":"string"},"resultView":{"type":"string","enum":["items","titles"]}});
    let mut find = detail.clone();
    for (key, value) in [
        ("watchlistItemId", json!({"type":"integer","minimum":1})),
        ("provider", json!({"type":"string","minLength":1})),
        ("providerId", json!({"type":"string","minLength":1})),
        ("mediaType", media.clone()),
        ("query", json!({"type":"string","minLength":1})),
    ] {
        find[key] = value;
    }

    let item = obj_all_required(
        json!({"id":{"type":"number"},"watchlistId":{"type":"number"},"provider":{"type":"string"},"providerId":{"type":"string"},"mediaType":media,"title":{"type":"string"},"parent":obj_all_required(json!({"providerId":{"type":["string","null"]},"title":{"type":["string","null"]}})),"episode":{"type":["string","null"]},"isWatched":{"type":"boolean"}}),
    );
    let title = obj_all_required(
        json!({"provider":{"type":"string"},"providerId":{"type":"string"},"mediaType":media,"title":{"type":"string"},"matchingItemCount":{"type":"number"}}),
    );
    let summary = summary_schema(&media);
    let item_props = json!({"items":{"type":"array","items":item},"titles":{"type":"array","items":title},"nextCursor":{"type":"string"}});
    let summary_page = output(
        json!({"watchlists":{"type":"array","items":summary},"nextCursor":{"type":"string"}}),
        Some(json!(["watchlists"])),
    );
    let item_page = output(item_props.clone(), None);
    let mut detail_props = item_props;
    detail_props["watchlist"] = summary;
    detail_props["orderToken"] = json!({"type":"string"});
    let detail_page = output(detail_props, Some(json!(["watchlist"])));
    let read = annotations(true, false, None);

    [
        ("list_watchlists", "List watchlists", "List watchlist summaries using Janus's supported sort order.", page, json!([]), summary_page.clone(), LIST_FIELDS, DiscoveryOperation::List),
        ("search_watchlists", "Search watchlists", "Find watchlist summaries by a case-insensitive partial name.", search, json!(["query"]), summary_page, SEARCH_FIELDS, DiscoveryOperation::Search),
        ("get_watchlist", "Get watchlist", r#"Get one watchlist with summary counts and a cursor-paginated result page. Use resultView: "items" | "titles" to choose individual entries or titles that group all episodes from the same TV show and issues from the same series."#, detail, json!(["watchlistId"]), detail_page, GET_FIELDS, DiscoveryOperation::Get),
        ("find_watchlist_items", "Find watchlist items", r#"Find watchlist items by a Janus watchlist item ID; explicit provider, provider ID, and media type; or case-insensitive title, parent-title, and episode text. Use resultView: "items" | "titles" to choose individual entries or collapsed titles; titles groups all matching episodes from the same TV show, or issues from the same series, into one title result with a matching-item count."#, find, json!(["watchlistId"]), item_page, FIND_FIELDS, DiscoveryOperation::Find),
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

pub fn summary_schema(media: &Value) -> Value {
    let null_str = json!({"type":["string","null"]});
    let null_num = json!({"type":["number","null"]});
    let stored_item = obj_all_required(json!({
        "id":{"type":"number"}, "watchlistId":{"type":"number"}, "tmdbId":{"type":"string"},
        "source":{"type":"string"}, "mediaType":media, "title":{"type":"string"},
        "parentId":null_str, "parentTitle":null_str, "season":null_num, "episode":null_str,
        "posterPath":null_str, "releaseDate":null_str, "voteAverage":null_num, "runtime":null_num,
        "customRank":null_num, "isWatched":{"type":"boolean"},
        "authors":{"anyOf":[{"type":"array","items":{"type":"string"}},{"type":"null"}]},
        "addedAt":{"type":"string"},
    }));
    let stats = obj_all_required(json!({
        "totalItems":{"type":"number"}, "watchedItems":{"type":"number"}, "progress":{"type":"number"},
        "nextUnwatched":{"anyOf":[stored_item,{"type":"null"}]}, "coverImage":null_str,
        "coverMediaType":{"anyOf":[media,{"type":"null"}]},
    }));
    obj_all_required(json!({
        "id":{"type":"number"}, "name":{"type":"string"}, "description":null_str,
        "itemOrderMode":{"type":"string","enum":["release","custom"]}, "createdAt":{"type":"string"},
        "updatedAt":null_str, "lastWatchedAt":null_str, "lastItemAddedAt":null_str,
        "pausedAt":null_str, "stats":stats,
    }))
}
