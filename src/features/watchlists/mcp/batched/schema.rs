use super::super::id_batch;
use super::Contract;
use super::parse::BatchTool;
use crate::features::watchlists::mcp::{object_schema, output_schema};
use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{Map, Value, json};
use std::sync::Arc;

const REORDER_FIELDS: &[&str] = &["reorders"];
const WRITE_FIELDS: &[&str] = &["watchlists"];
const EDIT_ITEM_FIELDS: &[&str] = &["edits"];
const WATCHED_FIELDS: &[&str] = &["updates"];
const SKIP_FIELDS: &[&str] = &["watchlistIds"];
const DELETE_FIELDS: &[&str] = &["watchlistIds"];

fn write_output_schema() -> Arc<Map<String, Value>> {
    let batch = json!({"type":"object","properties":{"index":{"type":"integer","minimum":0},"success":{"type":"boolean"},"code":{"type":"string"},"message":{"type":"string"},"watchlistId":{"type":"number"},"watchlist":{"type":"object","properties":{"id":{"type":"number"},"name":{"type":"string"},"description":{"type":["string","null"]},"itemOrderMode":{"type":"string","enum":["release","custom"]}},"required":["id","name","description","itemOrderMode"]}},"required":["index","success","code","message"]});
    output_schema(
        json!({"results":{"type":"array","items":batch}}),
        Some(json!(["results"])),
    )
}

pub(super) fn build_contracts() -> Vec<Contract> {
    let write_schema = write_output_schema();

    let mut reorder = Tool::new(
        "reorder_watchlist_items",
        "Reorder watchlist items",
        object_schema(
            json!({"reorders":{"type":"array","minItems":1,"items":{"type":"object","properties":{"watchlistId":{"type":"integer"},"movedItemId":{"type":"integer"},"referenceItemId":{"type":"integer"},"position":{"type":"string","enum":["before","after"]}}}}}),
            json!(["reorders"]),
        ),
    );
    reorder.title = Some("Reorder watchlist items".into());
    reorder.description = Some("Reorder one or more watchlist items within a custom-ordered watchlist, moving each item before or after a reference item. Each reorder targets an explicit watchlist, moved item ID, reference item ID, and before-or-after position, is processed independently, and returns an ordered result. Only custom-ordered watchlists accept reorders. This changes the order of items and is consequential, so confirm before applying.".into());
    reorder.output_schema = Some(output_schema(
        json!({"results":{"type":"array","items":{"type":"object","properties":{"index":{"type":"integer","minimum":0},"success":{"type":"boolean"},"code":{"type":"string"},"message":{"type":"string"},"watchlistId":{"type":"number"},"movedItemId":{"type":"number"},"referenceItemId":{"type":"number"}},"required":["index","success","code","message"]}}}),
        Some(json!(["results"])),
    ));
    reorder.annotations = Some(
        ToolAnnotations::new()
            .read_only(false)
            .destructive(true)
            .idempotent(false),
    );

    let mut create = Tool::new(
        "create_watchlists",
        "Create watchlists",
        object_schema(
            json!({"watchlists":{"type":"array","minItems":1,"items":{"type":"object","properties":{"name":{"type":"string"},"description":{"type":"string"},"itemOrderMode":{"type":"string","enum":["release","custom"]}}}}}),
            json!(["watchlists"]),
        ),
    );
    create.title = Some("Create watchlists".into());
    create.description = Some("Create one or more watchlists. Each requested watchlist is processed independently and returns an ordered result.".into());
    create.output_schema = Some(write_schema.clone());
    create.annotations = Some(ToolAnnotations::new().read_only(false).destructive(false));

    let mut update = Tool::new(
        "update_watchlists",
        "Update watchlists",
        object_schema(
            json!({
                "watchlists": {
                    "type": "array",
                    "minItems": 1,
                    "items": {
                        "type": "object",
                        "properties": {
                            "watchlistId": {"type": "number", "description": "Stable internal watchlist ID."},
                            "name": {"type": "string", "description": "New name; omit to keep the existing name. Null is not allowed."},
                            "description": {"type": ["string", "null"], "description": "New description; omit to keep it, or null or an empty string to clear it."},
                            "itemOrderMode": {"type": "string", "enum": ["release", "custom"], "description": "New order mode; omit to keep the existing mode."}
                        }
                    }
                }
            }),
            json!(["watchlists"]),
        ),
    );
    update.title = Some("Update watchlists".into());
    update.description = Some("Update one or more watchlists. Each requested watchlist is processed independently and returns an ordered result. Omit a field to keep its existing value; use null or an empty string only to clear the description. Name cannot be cleared, and each update must include at least one field to update.".into());
    update.output_schema = Some(write_schema);
    update.annotations = Some(ToolAnnotations::new().read_only(false).destructive(false));

    let mut edit_items = Tool::new(
        "edit_watchlist_items",
        "Edit watchlist item metadata",
        object_schema(
            json!({
                "edits": {
                    "type": "array",
                    "minItems": 1,
                    "items": {
                        "type": "object",
                        "properties": {
                            "watchlistId": {"type": "number", "description": "Stable internal watchlist ID."},
                            "watchlistItemId": {"type": "number", "description": "Stable internal watchlist item ID."},
                            "title": {"type": "string", "description": "New title; omit to keep the existing title. Null is not allowed."},
                            "parentTitle": {"type": ["string", "null"], "description": "New parent show or series title; omit to keep it, or null to clear it."},
                            "authors": {"type": ["array", "null"], "items": {"type": "string"}, "description": "New author names; omit to keep them, or null to clear them."},
                            "season": {"type": ["integer", "null"], "description": "New season number (0 to 9999); omit to keep it, or null to clear it."},
                            "episode": {"type": ["string", "null"], "description": "New episode, issue, or chapter label; omit to keep it, or null to clear it."},
                            "releaseDate": {"type": ["string", "null"], "description": "New YYYY or YYYY-MM-DD date; omit to keep it, or null to clear it."},
                            "runtime": {"type": ["integer", "null"], "description": "New runtime in minutes (greater than 0); omit to keep it, or null to clear it."},
                            "voteAverage": {"type": ["number", "null"], "description": "New rating from 0 to 10; omit to keep it, or null to clear it."},
                            "posterImage": {"type": ["string", "null"], "description": "New HTTPS URL or provider path beginning with /; omit to keep it, or null to clear it."}
                        }
                    }
                }
            }),
            json!(["edits"]),
        ),
    );
    edit_items.title = Some("Edit watchlist item metadata".into());
    edit_items.description = Some("Edit the stored title, release date, and poster image, plus media-specific metadata such as parent title, authors, season, episode or issue label, runtime, and rating, for one or more watchlist items. Each edit targets a stable internal watchlist item ID and is processed independently, returning an ordered result. Omit a field to keep its existing value; use null only to clear optional metadata fields. Title cannot be cleared. Each edit must include at least one field to update. Poster image must be an HTTPS URL or a provider path beginning with /. Release date must be YYYY or YYYY-MM-DD.".into());
    edit_items.output_schema = Some(output_schema(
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
                        "watchlistItemId": {"type": "number"}
                    },
                    "required": ["index", "success", "code", "message"]
                }
            }
        }),
        Some(json!(["results"])),
    ));
    edit_items.annotations = Some(
        ToolAnnotations::new()
            .read_only(false)
            .destructive(false)
            .idempotent(false),
    );

    let mut set_watched = Tool::new(
        "set_watchlist_items_watched",
        "Set watchlist items watched state",
        object_schema(
            json!({
                "updates": {
                    "type": "array",
                    "minItems": 1,
                    "items": {
                        "type": "object",
                        "properties": {
                            "watchlistItemId": {"type": "number"},
                            "isWatched": {"type": "boolean"},
                            "updateWatchlistRecency": {"type": "boolean"}
                        }
                    }
                }
            }),
            json!(["updates"]),
        ),
    );
    set_watched.title = Some("Set watchlist items watched state".into());
    set_watched.description = Some("Set watched state for one or more watchlist items by ID. Returns ordered, independent results. Recency updates only when an item changes to watched, unless disabled.".into());
    set_watched.output_schema = Some(output_schema(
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
                        "watchlistItemId": {"type": "number"}
                    },
                    "required": ["index", "success", "code", "message"]
                }
            }
        }),
        Some(json!(["results"])),
    ));
    set_watched.annotations = Some(
        ToolAnnotations::new()
            .read_only(false)
            .destructive(false)
            .idempotent(false),
    );

    let skip = id_batch::skip_tool(write_output_schema());
    let delete = id_batch::delete_tool(write_output_schema());

    vec![
        Contract {
            name: "reorder_watchlist_items",
            tool: reorder,
            accepted: REORDER_FIELDS,
            kind: BatchTool::Reorder,
        },
        Contract {
            name: "create_watchlists",
            tool: create,
            accepted: WRITE_FIELDS,
            kind: BatchTool::Create,
        },
        Contract {
            name: "update_watchlists",
            tool: update,
            accepted: WRITE_FIELDS,
            kind: BatchTool::Update,
        },
        Contract {
            name: "edit_watchlist_items",
            tool: edit_items,
            accepted: EDIT_ITEM_FIELDS,
            kind: BatchTool::EditItems,
        },
        Contract {
            name: "set_watchlist_items_watched",
            tool: set_watched,
            accepted: WATCHED_FIELDS,
            kind: BatchTool::SetWatched,
        },
        Contract {
            name: "skip_watchlists",
            tool: skip,
            accepted: SKIP_FIELDS,
            kind: BatchTool::Skip,
        },
        Contract {
            name: "delete_watchlists",
            tool: delete,
            accepted: DELETE_FIELDS,
            kind: BatchTool::Delete,
        },
    ]
}
