use super::Contract;
use super::parse::BatchTool;
use crate::features::watchlists::mcp::schema::{
    annotations, batch_input, batch_output, build_tool, obj_all_required,
};
use serde_json::json;

const REORDER_FIELDS: &[&str] = &["reorders"];
const WRITE_FIELDS: &[&str] = &["watchlists"];
const EDIT_ITEM_FIELDS: &[&str] = &["edits"];
const WATCHED_FIELDS: &[&str] = &["updates"];
const ID_FIELDS: &[&str] = &["watchlistIds"];

pub(super) fn build_contracts() -> Vec<Contract> {
    let write_out = batch_output(&[
        ("watchlistId", json!({"type":"number"})),
        (
            "watchlist",
            obj_all_required(json!({
                "id": {"type":"number"}, "name": {"type":"string"},
                "description": {"type":["string","null"]},
                "itemOrderMode": {"type":"string","enum":["release","custom"]},
            })),
        ),
    ]);
    let id_input = batch_input(
        "watchlistIds",
        json!({"type":"integer","exclusiveMinimum":0}),
    );

    [
        (
            "reorder_watchlist_items",
            "Reorder watchlist items",
            "Reorder one or more watchlist items within a custom-ordered watchlist, moving each item before or after a reference item. Each reorder targets an explicit watchlist, moved item ID, reference item ID, and before-or-after position, is processed independently, and returns an ordered result. Only custom-ordered watchlists accept reorders. This changes the order of items and is consequential, so confirm before applying.",
            batch_input("reorders", json!({"type":"object","properties":{"watchlistId":{"type":"integer"},"movedItemId":{"type":"integer"},"referenceItemId":{"type":"integer"},"position":{"type":"string","enum":["before","after"]}}})),
            batch_output(&[("watchlistId", json!({"type":"number"})), ("movedItemId", json!({"type":"number"})), ("referenceItemId", json!({"type":"number"}))]),
            annotations(false, true, Some(false)),
            REORDER_FIELDS,
            BatchTool::Reorder,
        ),
        (
            "create_watchlists",
            "Create watchlists",
            "Create one or more watchlists. Each requested watchlist is processed independently and returns an ordered result.",
            batch_input("watchlists", json!({"type":"object","properties":{"name":{"type":"string"},"description":{"type":"string"},"itemOrderMode":{"type":"string","enum":["release","custom"]}}})),
            write_out.clone(),
            annotations(false, false, None),
            WRITE_FIELDS,
            BatchTool::Create,
        ),
        (
            "update_watchlists",
            "Update watchlists",
            "Update one or more watchlists. Each requested watchlist is processed independently and returns an ordered result. Omit a field to keep its existing value; use null or an empty string only to clear the description. Name cannot be cleared, and each update must include at least one field to update.",
            batch_input("watchlists", json!({"type":"object","properties":{"watchlistId":{"type":"number","description":"Stable internal watchlist ID."},"name":{"type":"string","description":"New name; omit to keep the existing name. Null is not allowed."},"description":{"type":["string","null"],"description":"New description; omit to keep it, or null or an empty string to clear it."},"itemOrderMode":{"type":"string","enum":["release","custom"],"description":"New order mode; omit to keep the existing mode."}}})),
            write_out.clone(),
            annotations(false, false, None),
            WRITE_FIELDS,
            BatchTool::Update,
        ),
        (
            "edit_watchlist_items",
            "Edit watchlist item metadata",
            "Edit the stored title, release date, and poster image, plus media-specific metadata such as parent title, authors, season, episode or issue label, runtime, and rating, for one or more watchlist items. Each edit targets a stable internal watchlist item ID and is processed independently, returning an ordered result. Omit a field to keep its existing value; use null only to clear optional metadata fields. Title cannot be cleared. Each edit must include at least one field to update. Poster image must be an HTTPS URL or a provider path beginning with /. Release date must be YYYY or YYYY-MM-DD.",
            batch_input("edits", json!({"type":"object","properties":{"watchlistId":{"type":"number","description":"Stable internal watchlist ID."},"watchlistItemId":{"type":"number","description":"Stable internal watchlist item ID."},"title":{"type":"string","description":"New title; omit to keep the existing title. Null is not allowed."},"parentTitle":{"type":["string","null"],"description":"New parent show or series title; omit to keep it, or null to clear it."},"authors":{"type":["array","null"],"items":{"type":"string"},"description":"New author names; omit to keep them, or null to clear them."},"season":{"type":["integer","null"],"description":"New season number (0 to 9999); omit to keep it, or null to clear it."},"episode":{"type":["string","null"],"description":"New episode, issue, or chapter label; omit to keep it, or null to clear it."},"releaseDate":{"type":["string","null"],"description":"New YYYY or YYYY-MM-DD date; omit to keep it, or null to clear it."},"runtime":{"type":["integer","null"],"description":"New runtime in minutes (greater than 0); omit to keep it, or null to clear it."},"voteAverage":{"type":["number","null"],"description":"New rating from 0 to 10; omit to keep it, or null to clear it."},"posterImage":{"type":["string","null"],"description":"New HTTPS URL or provider path beginning with /; omit to keep it, or null to clear it."}}})),
            batch_output(&[("watchlistId", json!({"type":"number"})), ("watchlistItemId", json!({"type":"number"}))]),
            annotations(false, false, Some(false)),
            EDIT_ITEM_FIELDS,
            BatchTool::EditItems,
        ),
        (
            "set_watchlist_items_watched",
            "Set watchlist items watched state",
            "Set watched state for one or more watchlist items by ID. Returns ordered, independent results. Recency updates only when an item changes to watched, unless disabled.",
            batch_input("updates", json!({"type":"object","properties":{"watchlistItemId":{"type":"number"},"isWatched":{"type":"boolean"},"updateWatchlistRecency":{"type":"boolean"}}})),
            batch_output(&[("watchlistItemId", json!({"type":"number"}))]),
            annotations(false, false, Some(false)),
            WATCHED_FIELDS,
            BatchTool::SetWatched,
        ),
        (
            "skip_watchlists",
            "Skip watchlists",
            "Skip one or more watchlists using Janus's existing recency behavior. Each requested watchlist is processed independently and returns an ordered result.",
            id_input.clone(),
            write_out.clone(),
            annotations(false, false, None),
            ID_FIELDS,
            BatchTool::Skip,
        ),
        (
            "delete_watchlists",
            "Delete watchlists",
            "Permanently delete one or more watchlists and their watchlist items. Each requested watchlist is processed independently and returns an ordered result.",
            id_input,
            write_out,
            annotations(false, true, None),
            ID_FIELDS,
            BatchTool::Delete,
        ),
    ]
    .into_iter()
    .map(|(name, title, description, input, out, ann, accepted, kind)| Contract {
        name,
        tool: build_tool(name, title, description, input, out, ann),
        accepted,
        kind,
    })
    .collect()
}
