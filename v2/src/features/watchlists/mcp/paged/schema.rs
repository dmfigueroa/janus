use super::Contract;
use crate::features::watchlists::discovery::{DiscoveryOperation, media_type_strings};
use crate::features::watchlists::mcp::{object_schema, output_schema};
use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{Map, Value, json};
use std::sync::Arc;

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

pub fn summary_schema(media: &Value) -> Value {
    let nullable_string = json!({"type":["string","null"]});
    let next_unwatched = stored_watchlist_item_schema(media);
    json!({"type":"object","properties":{"id":{"type":"number"},"name":{"type":"string"},"description":nullable_string,"itemOrderMode":{"type":"string","enum":["release","custom"]},"createdAt":{"type":"string"},"updatedAt":nullable_string,"lastWatchedAt":nullable_string,"lastItemAddedAt":nullable_string,"pausedAt":nullable_string,"stats":{"type":"object","properties":{"totalItems":{"type":"number"},"watchedItems":{"type":"number"},"progress":{"type":"number"},"nextUnwatched":next_unwatched,"coverImage":nullable_string,"coverMediaType":{"anyOf":[media,{"type":"null"}]}},"required":["totalItems","watchedItems","progress","nextUnwatched","coverImage","coverMediaType"]}},"required":["id","name","description","itemOrderMode","createdAt","updatedAt","lastWatchedAt","lastItemAddedAt","pausedAt","stats"]})
}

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
