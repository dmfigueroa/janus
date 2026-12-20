mod parse;
mod run;

use super::{
    McpCallError,
    batch::{BatchEnvelope, INTERNAL_ERROR_MESSAGE, IndexedResult},
    parse::non_empty_array,
    schema::*,
};
use crate::features::watchlists::Watchlists;
use parse::{BatchTool, parse_entries};
use rmcp::model::Tool;
use serde::Serialize;
use serde_json::{Map, Number, Value, json};
use std::sync::LazyLock;

pub struct Contract {
    pub name: &'static str,
    pub tool: Tool,
    pub accepted: &'static [&'static str],
    kind: BatchTool,
}

static CONTRACTS: LazyLock<Vec<Contract>> = LazyLock::new(build_contracts);

pub fn contract(name: &str) -> Option<&'static Contract> {
    CONTRACTS.iter().find(|contract| contract.name == name)
}
pub fn contracts() -> &'static [Contract] {
    &CONTRACTS
}

fn build_contracts() -> Vec<Contract> {
    let order = enm(&["release", "custom"]);
    let write_out = batch_out(&[
        ("watchlistId", n()),
        (
            "watchlist",
            req_obj(json!({"id": n(), "name": s(), "description": ns(), "itemOrderMode": order})),
        ),
    ]);
    let id_input = batch_in(
        "watchlistIds",
        json!({"type": "integer", "exclusiveMinimum": 0}),
    );
    let desc = |mut schema: Value, text: &str| {
        schema["description"] = json!(text);
        schema
    };

    [
        ("reorder_watchlist_items", "Reorder watchlist items",
         "Reorder one or more watchlist items within a custom-ordered watchlist, moving each item before or after a reference item. Each reorder targets an explicit watchlist, moved item ID, reference item ID, and before-or-after position, is processed independently, and returns an ordered result. Only custom-ordered watchlists accept reorders. This changes the order of items and is consequential, so confirm before applying.",
         batch_in("reorders", json!({"type": "object", "properties": {"watchlistId": int(), "movedItemId": int(), "referenceItemId": int(), "position": enm(&["before", "after"])}})),
         batch_out(&[("watchlistId", n()), ("movedItemId", n()), ("referenceItemId", n())]),
         ann(false, true, Some(false)), &["reorders"][..], BatchTool::Reorder),
        ("create_watchlists", "Create watchlists",
         "Create one or more watchlists. Each requested watchlist is processed independently and returns an ordered result.",
         batch_in("watchlists", json!({"type": "object", "properties": {"name": s(), "description": s(), "itemOrderMode": order}})),
         write_out.clone(), ann(false, false, None), &["watchlists"], BatchTool::Create),
        ("update_watchlists", "Update watchlists",
         "Update one or more watchlists. Each requested watchlist is processed independently and returns an ordered result. Omit a field to keep its existing value; use null or an empty string only to clear the description. Name cannot be cleared, and each update must include at least one field to update.",
         batch_in("watchlists", json!({"type": "object", "properties": {
             "watchlistId": desc(n(), "Stable internal watchlist ID."),
             "name": desc(s(), "New name; omit to keep the existing name. Null is not allowed."),
             "description": desc(ns(), "New description; omit to keep it, or null or an empty string to clear it."),
             "itemOrderMode": desc(order, "New order mode; omit to keep the existing mode."),
         }})),
         write_out.clone(), ann(false, false, None), &["watchlists"], BatchTool::Update),
        ("edit_watchlist_items", "Edit watchlist item metadata",
         "Edit the stored title, release date, and poster image, plus media-specific metadata such as parent title, authors, season, episode or issue label, runtime, and rating, for one or more watchlist items. Each edit targets a stable internal watchlist item ID and is processed independently, returning an ordered result. Omit a field to keep its existing value; use null only to clear optional metadata fields. Title cannot be cleared. Each edit must include at least one field to update. Poster image must be an HTTPS URL or a provider path beginning with /. Release date must be YYYY or YYYY-MM-DD.",
         batch_in("edits", json!({"type": "object", "properties": {
             "watchlistId": desc(n(), "Stable internal watchlist ID."),
             "watchlistItemId": desc(n(), "Stable internal watchlist item ID."),
             "title": desc(s(), "New title; omit to keep the existing title. Null is not allowed."),
             "parentTitle": desc(ns(), "New parent show or series title; omit to keep it, or null to clear it."),
             "authors": desc(json!({"type": ["array", "null"], "items": s()}), "New author names; omit to keep them, or null to clear them."),
             "season": desc(json!({"type": ["integer", "null"]}), "New season number (0 to 9999); omit to keep it, or null to clear it."),
             "episode": desc(ns(), "New episode, issue, or chapter label; omit to keep it, or null to clear it."),
             "releaseDate": desc(ns(), "New YYYY or YYYY-MM-DD date; omit to keep it, or null to clear it."),
             "runtime": desc(json!({"type": ["integer", "null"]}), "New runtime in minutes (greater than 0); omit to keep it, or null to clear it."),
             "voteAverage": desc(nn(), "New rating from 0 to 10; omit to keep it, or null to clear it."),
             "posterImage": desc(ns(), "New HTTPS URL or provider path beginning with /; omit to keep it, or null to clear it."),
         }})),
         batch_out(&[("watchlistId", n()), ("watchlistItemId", n())]),
         ann(false, false, Some(false)), &["edits"], BatchTool::EditItems),
        ("set_watchlist_items_watched", "Set watchlist items watched state",
         "Set watched state for one or more watchlist items by ID. Returns ordered, independent results. Recency updates only when an item changes to watched, unless disabled.",
         batch_in("updates", json!({"type": "object", "properties": {"watchlistItemId": n(), "isWatched": b(), "updateWatchlistRecency": b()}})),
         batch_out(&[("watchlistItemId", n())]),
         ann(false, false, Some(false)), &["updates"], BatchTool::SetWatched),
        ("skip_watchlists", "Skip watchlists",
         "Skip one or more watchlists using Janus's existing recency behavior. Each requested watchlist is processed independently and returns an ordered result.",
         id_input.clone(), write_out.clone(), ann(false, false, None), &["watchlistIds"], BatchTool::Skip),
        ("delete_watchlists", "Delete watchlists",
         "Permanently delete one or more watchlists and their watchlist items. Each requested watchlist is processed independently and returns an ordered result.",
         id_input, write_out, ann(false, true, None), &["watchlistIds"], BatchTool::Delete),
    ]
    .into_iter()
    .map(|(name, title, description, input, out, annotations, accepted, kind)| Contract {
        name,
        tool: build_tool(name, title, description, input, out, annotations),
        accepted,
        kind,
    })
    .collect()
}

pub(super) async fn call(
    lists: &Watchlists,
    contract: &Contract,
    mut arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    arguments.retain(|key, _| contract.accepted.contains(&key.as_str()));
    let (key, empty_message) = contract.kind.entries();
    let entries = non_empty_array(&arguments, key, empty_message)?;
    Ok(run::run_batch(lists, parse_entries(contract.kind, entries)?).await)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedWatchlist {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    pub item_order_mode: &'static str,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchEntry {
    success: bool,
    code: &'static str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    watchlist_id: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    watchlist_item_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    moved_item_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reference_item_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    watchlist: Option<Box<CreatedWatchlist>>,
}

impl BatchEntry {
    pub fn done(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            success: true,
            code,
            message: message.into(),
            ..Self::default()
        }
    }
    pub fn failed(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            success: false,
            code,
            message: message.into(),
            ..Self::default()
        }
    }
    pub fn is_success(&self) -> bool {
        self.success
    }
    pub fn with_watchlist_id(self, watchlist_id: impl Into<Option<i64>>) -> Self {
        self.with_raw_watchlist_id(watchlist_id.into().map(Number::from))
    }
    pub(super) fn with_raw_watchlist_id(mut self, watchlist_id: Option<Number>) -> Self {
        self.watchlist_id = watchlist_id;
        self
    }
    pub fn with_watchlist_item_id(mut self, watchlist_item_id: impl Into<Option<i64>>) -> Self {
        self.watchlist_item_id = watchlist_item_id.into();
        self
    }
    pub fn with_moved_item_id(mut self, moved_item_id: impl Into<Option<i64>>) -> Self {
        self.moved_item_id = moved_item_id.into();
        self
    }
    pub fn with_reference_item_id(mut self, reference_item_id: impl Into<Option<i64>>) -> Self {
        self.reference_item_id = reference_item_id.into();
        self
    }
    pub fn with_watchlist(mut self, watchlist: CreatedWatchlist) -> Self {
        self.watchlist = Some(Box::new(watchlist));
        self
    }
}

pub fn render(entries: Vec<BatchEntry>) -> Value {
    let results = entries
        .into_iter()
        .enumerate()
        .map(|(index, outcome)| IndexedResult { index, outcome })
        .collect();
    serde_json::to_value(BatchEnvelope { results }).expect("batch response serializes")
}

pub fn internal_error() -> BatchEntry {
    BatchEntry::failed("internal_error", INTERNAL_ERROR_MESSAGE)
}
