//! MCP batch contracts: tools whose results are ordered per-entry outcomes.

use super::{McpCallError, object_schema, output_schema};
use crate::features::watchlists::{
    ItemOrderMode, Watchlists,
    reorder::{Reorder, ReorderOutcome},
    write::{
        FieldPatch, ItemTitle, NewWatchlist, PosterPath, ReleaseDate, SetWatched,
        SetWatchedOutcome, UpdateOutcome, WatchlistChanges, WatchlistItemChanges,
    },
};
use rmcp::model::{Tool, ToolAnnotations};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::sync::{Arc, LazyLock};

const REORDER_FIELDS: &[&str] = &["reorders"];
const WRITE_FIELDS: &[&str] = &["watchlists"];
const EDIT_ITEM_FIELDS: &[&str] = &["edits"];
const WATCHED_FIELDS: &[&str] = &["updates"];

pub struct Contract {
    pub name: &'static str,
    pub tool: Tool,
    pub accepted: &'static [&'static str],
    kind: BatchTool,
}

static CONTRACTS: LazyLock<Vec<Contract>> = LazyLock::new(build_contracts);

/// Declarations for every batch-shaped tool, in protocol listing order.
pub(super) fn tools() -> Vec<Tool> {
    CONTRACTS
        .iter()
        .map(|contract| contract.tool.clone())
        .collect()
}

pub(super) fn tool(name: &str) -> Option<Tool> {
    contract(name).map(|contract| contract.tool.clone())
}

pub fn contract(name: &str) -> Option<&'static Contract> {
    CONTRACTS.iter().find(|contract| contract.name == name)
}

pub fn contracts() -> &'static [Contract] {
    &CONTRACTS
}

pub(super) async fn call(
    lists: &Watchlists,
    contract: &Contract,
    arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    let mut arguments = arguments;
    arguments.retain(|key, _| contract.accepted.contains(&key.as_str()));
    let (key, empty_message) = contract.kind.entries();
    let entries = entries(&arguments, key, empty_message)?;
    if !entries
        .iter()
        .all(|entry| contract.kind.shape_is_valid(entry))
    {
        return Err(McpCallError::InvalidRequest(
            contract.kind.invalid_message().into(),
        ));
    }
    Ok(run_batch(lists, contract.kind, entries).await)
}

fn entries<'a>(
    arguments: &'a Map<String, Value>,
    key: &str,
    message: &str,
) -> Result<&'a [Value], McpCallError> {
    arguments
        .get(key)
        .and_then(Value::as_array)
        .filter(|entries| !entries.is_empty())
        .map(Vec::as_slice)
        .ok_or_else(|| McpCallError::InvalidRequest(message.into()))
}

/// Created watchlist payload returned by `create_watchlists`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedWatchlist {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    pub item_order_mode: &'static str,
}

/// One ordered batch-tool outcome. Serialized with camelCase optional identity fields.
#[derive(Debug)]
pub struct BatchEntry {
    success: bool,
    code: &'static str,
    message: String,
    watchlist_id: Option<i64>,
    watchlist_item_id: Option<i64>,
    moved_item_id: Option<i64>,
    reference_item_id: Option<i64>,
    watchlist: Option<CreatedWatchlist>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BatchResultRow {
    index: usize,
    success: bool,
    code: &'static str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    watchlist_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    watchlist_item_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    moved_item_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reference_item_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    watchlist: Option<CreatedWatchlist>,
}

#[derive(Serialize)]
struct BatchResponse {
    results: Vec<BatchResultRow>,
}

impl BatchEntry {
    fn blank(success: bool, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            success,
            code,
            message: message.into(),
            watchlist_id: None,
            watchlist_item_id: None,
            moved_item_id: None,
            reference_item_id: None,
            watchlist: None,
        }
    }

    pub fn done(code: &'static str, message: impl Into<String>) -> Self {
        Self::blank(true, code, message)
    }

    pub fn failed(code: &'static str, message: impl Into<String>) -> Self {
        Self::blank(false, code, message)
    }

    pub fn with_watchlist_id(mut self, watchlist_id: i64) -> Self {
        self.watchlist_id = Some(watchlist_id);
        self
    }

    pub fn with_watchlist_item_id(mut self, watchlist_item_id: i64) -> Self {
        self.watchlist_item_id = Some(watchlist_item_id);
        self
    }

    pub fn with_moved_item_id(mut self, moved_item_id: i64) -> Self {
        self.moved_item_id = Some(moved_item_id);
        self
    }

    pub fn with_reference_item_id(mut self, reference_item_id: i64) -> Self {
        self.reference_item_id = Some(reference_item_id);
        self
    }

    pub fn with_watchlist(mut self, watchlist: CreatedWatchlist) -> Self {
        self.watchlist = Some(watchlist);
        self
    }

    fn into_row(self, index: usize) -> BatchResultRow {
        BatchResultRow {
            index,
            success: self.success,
            code: self.code,
            message: self.message,
            watchlist_id: self.watchlist_id,
            watchlist_item_id: self.watchlist_item_id,
            moved_item_id: self.moved_item_id,
            reference_item_id: self.reference_item_id,
            watchlist: self.watchlist,
        }
    }
}

#[derive(Clone, Copy)]
enum BatchTool {
    Create,
    Update,
    Reorder,
    EditItems,
    SetWatched,
}

impl BatchTool {
    fn entries(self) -> (&'static str, &'static str) {
        match self {
            Self::Create | Self::Update => ("watchlists", "watchlists must be a non-empty array"),
            Self::Reorder => ("reorders", "reorders must be a non-empty array"),
            Self::EditItems => ("edits", "edits must be a non-empty array"),
            Self::SetWatched => ("updates", "updates must be a non-empty array"),
        }
    }

    fn invalid_message(self) -> &'static str {
        match self {
            Self::Create | Self::Update => "Invalid watchlist input",
            Self::Reorder => "Invalid reorder input",
            Self::EditItems => "Invalid watchlist item edit input",
            Self::SetWatched => "Invalid watchlist item watched input",
        }
    }

    fn shape_is_valid(self, entry: &Value) -> bool {
        match self {
            Self::Create => create_shape_is_valid(entry),
            Self::Update => update_shape_is_valid(entry),
            Self::Reorder => reorder_shape_is_valid(entry),
            Self::EditItems => edit_item_shape_is_valid(entry),
            Self::SetWatched => watched_shape_is_valid(entry),
        }
    }

    async fn run_entry(self, lists: &Watchlists, entry: Value, index: usize) -> BatchEntry {
        match self {
            Self::Create => create_entry(lists, entry, index).await,
            Self::Update => update_entry(lists, entry, index).await,
            Self::Reorder => reorder_entry(lists, entry, index).await,
            Self::EditItems => edit_item_entry(lists, entry, index).await,
            Self::SetWatched => watched_entry(lists, entry, index).await,
        }
    }
}

async fn run_batch(lists: &Watchlists, tool: BatchTool, entries: &[Value]) -> Value {
    let mut results = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().cloned().enumerate() {
        results.push(tool.run_entry(lists, entry, index).await);
    }
    render(results)
}

pub fn render(entries: Vec<BatchEntry>) -> Value {
    let response = BatchResponse {
        results: entries
            .into_iter()
            .enumerate()
            .map(|(index, entry)| entry.into_row(index))
            .collect(),
    };
    // BatchResultRow only holds JSON-safe scalars and CreatedWatchlist.
    serde_json::to_value(response).expect("batch response serializes")
}

pub fn internal_error() -> BatchEntry {
    BatchEntry::failed(
        "internal_error",
        "The operation failed unexpectedly. Verify its state before retrying.",
    )
}

async fn create_entry(lists: &Watchlists, entry: Value, index: usize) -> BatchEntry {
    let input = match create_input(&entry) {
        Ok(input) => input,
        Err(message) => return BatchEntry::failed("validation_error", message),
    };
    match lists.create_watchlist(input).await {
        Ok(watchlist) => {
            BatchEntry::done("created", "Watchlist created.").with_watchlist(CreatedWatchlist {
                id: watchlist.id,
                name: watchlist.name,
                description: watchlist.description,
                item_order_mode: watchlist.item_order_mode.as_str(),
            })
        }
        Err(error) => {
            eprintln!("MCP create failed for batch entry {index}: {error}");
            internal_error()
        }
    }
}

async fn update_entry(lists: &Watchlists, entry: Value, index: usize) -> BatchEntry {
    let changes = match update_input(&entry) {
        Ok(changes) => changes,
        Err(message) => {
            return match entry.get("watchlistId").and_then(Value::as_i64) {
                Some(watchlist_id) => {
                    BatchEntry::failed("validation_error", message).with_watchlist_id(watchlist_id)
                }
                None => BatchEntry::failed("validation_error", message),
            };
        }
    };
    let watchlist_id = changes.watchlist_id;
    match lists.update_watchlist(changes).await {
        Ok(UpdateOutcome::Updated) => {
            BatchEntry::done("updated", "Watchlist updated.").with_watchlist_id(watchlist_id)
        }
        Ok(UpdateOutcome::NotFound) => {
            BatchEntry::failed("not_found", "Watchlist not found.").with_watchlist_id(watchlist_id)
        }
        Err(error) => {
            eprintln!(
                "MCP update failed for watchlist {watchlist_id}, batch entry {index}: {error}"
            );
            internal_error()
        }
    }
}

async fn reorder_entry(lists: &Watchlists, entry: Value, index: usize) -> BatchEntry {
    let outcome = match (
        entry.get("watchlistId").and_then(Value::as_i64),
        serde_json::from_value::<Reorder>(entry.clone()),
    ) {
        (Some(watchlist_id), Ok(reorder)) => match lists.reorder(watchlist_id, reorder).await {
            Ok(ReorderOutcome::Reordered) => {
                BatchEntry::done("reordered", "Watchlist items reordered.")
            }
            Ok(ReorderOutcome::Rejected(failure)) => {
                BatchEntry::failed(failure.code(), failure.message())
            }
            Err(error) => {
                eprintln!(
                    "MCP reorder failed for watchlist {watchlist_id}, batch entry {index}: {error}"
                );
                return internal_error();
            }
        },
        _ => BatchEntry::failed(
            "validation_error",
            "watchlistId, movedItemId, referenceItemId, and position are required.",
        ),
    };
    attach_reorder_ids(outcome, &entry)
}

async fn edit_item_entry(lists: &Watchlists, entry: Value, index: usize) -> BatchEntry {
    let changes = match edit_item_input(&entry) {
        Ok(changes) => changes,
        Err(message) => {
            let outcome = BatchEntry::failed("validation_error", message);
            return attach_edit_item_ids(outcome, &entry);
        }
    };
    let watchlist_id = changes.watchlist_id();
    let item_id = changes.item_id();
    match lists.edit_watchlist_item(changes).await {
        Ok(UpdateOutcome::Updated) => BatchEntry::done("edited", "Watchlist item edited.")
            .with_watchlist_id(watchlist_id)
            .with_watchlist_item_id(item_id),
        Ok(UpdateOutcome::NotFound) => BatchEntry::failed("not_found", "Watchlist item not found.")
            .with_watchlist_id(watchlist_id)
            .with_watchlist_item_id(item_id),
        Err(error) => {
            eprintln!(
                "MCP edit failed for watchlist {watchlist_id}, item {item_id}, batch entry {index}: {error}"
            );
            internal_error()
        }
    }
}

async fn watched_entry(lists: &Watchlists, entry: Value, index: usize) -> BatchEntry {
    let Some(object) = entry.as_object() else {
        return BatchEntry::failed(
            "validation_error",
            "watchlistItemId and isWatched are required.",
        );
    };
    let item_id = object.get("watchlistItemId").and_then(Value::as_i64);
    let with_item = |outcome: BatchEntry| match item_id {
        Some(id) => outcome.with_watchlist_item_id(id),
        None => outcome,
    };
    let Some(is_watched) = object.get("isWatched").and_then(Value::as_bool) else {
        return with_item(BatchEntry::failed(
            "validation_error",
            "watchlistItemId and isWatched are required.",
        ));
    };
    let Some(item_id) = item_id else {
        if object.get("watchlistItemId").is_some_and(Value::is_number) {
            return with_item(BatchEntry::failed("not_found", "Item not found."));
        }
        return with_item(BatchEntry::failed(
            "validation_error",
            "watchlistItemId and isWatched are required.",
        ));
    };
    let update_watchlist_recency = object
        .get("updateWatchlistRecency")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    match lists
        .set_watched(SetWatched {
            item_id,
            is_watched,
            update_watchlist_recency,
            expect_watchlist_id: None,
        })
        .await
    {
        Ok(SetWatchedOutcome::Updated { .. } | SetWatchedOutcome::Unchanged { .. }) => with_item(
            BatchEntry::done("watched_updated", "Watchlist item watched state updated."),
        ),
        Ok(SetWatchedOutcome::NotFound) => {
            with_item(BatchEntry::failed("not_found", "Item not found."))
        }
        Err(error) => {
            eprintln!("MCP set watched failed for item {item_id}, batch entry {index}: {error}");
            internal_error()
        }
    }
}

fn watched_shape_is_valid(entry: &Value) -> bool {
    let Some(object) = entry.as_object() else {
        return false;
    };
    if object
        .get("watchlistItemId")
        .is_some_and(|value| !value.is_number())
    {
        return false;
    }
    for key in ["isWatched", "updateWatchlistRecency"] {
        if object.get(key).is_some_and(|value| !value.is_boolean()) {
            return false;
        }
    }
    true
}

fn attach_reorder_ids(outcome: BatchEntry, entry: &Value) -> BatchEntry {
    let mut outcome = outcome;
    if let Some(watchlist_id) = entry.get("watchlistId").and_then(Value::as_i64) {
        outcome = outcome.with_watchlist_id(watchlist_id);
    }
    if let Some(moved_item_id) = entry.get("movedItemId").and_then(Value::as_i64) {
        outcome = outcome.with_moved_item_id(moved_item_id);
    }
    if let Some(reference_item_id) = entry.get("referenceItemId").and_then(Value::as_i64) {
        outcome = outcome.with_reference_item_id(reference_item_id);
    }
    outcome
}

fn attach_edit_item_ids(outcome: BatchEntry, entry: &Value) -> BatchEntry {
    let mut outcome = outcome;
    if let Some(watchlist_id) = entry.get("watchlistId").and_then(Value::as_i64) {
        outcome = outcome.with_watchlist_id(watchlist_id);
    }
    if let Some(watchlist_item_id) = entry.get("watchlistItemId").and_then(Value::as_i64) {
        outcome = outcome.with_watchlist_item_id(watchlist_item_id);
    }
    outcome
}

fn write_output_schema() -> Arc<Map<String, Value>> {
    let batch = json!({"type":"object","properties":{"index":{"type":"integer","minimum":0},"success":{"type":"boolean"},"code":{"type":"string"},"message":{"type":"string"},"watchlistId":{"type":"number"},"watchlist":{"type":"object","properties":{"id":{"type":"number"},"name":{"type":"string"},"description":{"type":["string","null"]},"itemOrderMode":{"type":"string","enum":["release","custom"]}},"required":["id","name","description","itemOrderMode"]}},"required":["index","success","code","message"]});
    output_schema(
        json!({"results":{"type":"array","items":batch}}),
        Some(json!(["results"])),
    )
}

fn build_contracts() -> Vec<Contract> {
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
                            "releaseDate": {"type": ["string", "null"], "description": "New YYYY or YYYY-MM-DD date; omit to keep it, or null to clear it."},
                            "posterImage": {"type": ["string", "null"], "description": "New HTTPS URL or provider path beginning with /; omit to keep it, or null to clear it."}
                        }
                    }
                }
            }),
            json!(["edits"]),
        ),
    );
    edit_items.title = Some("Edit watchlist item metadata".into());
    edit_items.description = Some("Edit the stored title, release date, and poster image of one or more watchlist items. Each edit targets a stable internal watchlist item ID and is processed independently, returning an ordered result. Omit a field to keep its existing value; use null only to clear release date or poster image. Title cannot be cleared. Each edit must include at least one field to update. Poster image must be an HTTPS URL or a provider path beginning with /. Release date must be YYYY or YYYY-MM-DD.".into());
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
    ]
}

/// Missing fields are per-entry validation failures, not whole-request ones.
fn reorder_shape_is_valid(entry: &Value) -> bool {
    entry.is_object()
        && !["watchlistId", "movedItemId", "referenceItemId"]
            .iter()
            .any(|key| {
                entry
                    .get(*key)
                    .is_some_and(|value| value.as_i64().is_none())
            })
        && entry
            .get("position")
            .is_none_or(|value| matches!(value.as_str(), Some("before" | "after")))
}

fn create_shape_is_valid(entry: &Value) -> bool {
    let Some(object) = entry.as_object() else {
        return false;
    };
    for key in ["name", "description"] {
        if object.get(key).is_some_and(|value| !value.is_string()) {
            return false;
        }
    }
    object
        .get("itemOrderMode")
        .is_none_or(|value| matches!(value.as_str(), Some("release" | "custom")))
}

fn update_shape_is_valid(entry: &Value) -> bool {
    let Some(object) = entry.as_object() else {
        return false;
    };
    if object
        .get("watchlistId")
        .is_some_and(|value| !value.is_number())
    {
        return false;
    }
    if object.get("name").is_some_and(|value| !value.is_string()) {
        return false;
    }
    if object
        .get("description")
        .is_some_and(|value| !value.is_string() && !value.is_null())
    {
        return false;
    }
    object
        .get("itemOrderMode")
        .is_none_or(|value| matches!(value.as_str(), Some("release" | "custom")))
}

fn edit_item_shape_is_valid(entry: &Value) -> bool {
    let Some(object) = entry.as_object() else {
        return false;
    };
    for key in ["watchlistId", "watchlistItemId"] {
        if object.get(key).is_some_and(|value| !value.is_number()) {
            return false;
        }
    }
    if object.get("title").is_some_and(|value| !value.is_string()) {
        return false;
    }
    for key in ["releaseDate", "posterImage"] {
        if object
            .get(key)
            .is_some_and(|value| !value.is_string() && !value.is_null())
        {
            return false;
        }
    }
    true
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn expected_string(value: &Value) -> String {
    format!("Expected string, received {}", type_name(value))
}

fn order_mode(value: &Value) -> Result<ItemOrderMode, String> {
    let Some(text) = value.as_str() else {
        return Err(expected_string(value));
    };
    ItemOrderMode::parse(text).ok_or_else(|| {
        format!("Invalid enum value. Expected 'release' | 'custom', received '{text}'")
    })
}

fn create_input(entry: &Value) -> Result<NewWatchlist, String> {
    let object = entry
        .as_object()
        .ok_or_else(|| format!("Expected object, received {}", type_name(entry)))?;
    let name = match object.get("name") {
        None | Some(Value::Null) => return Err("Name is required".into()),
        Some(Value::String(name)) => {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                return Err("Name is required".into());
            }
            trimmed.to_owned()
        }
        Some(value) => return Err(expected_string(value)),
    };
    let description = match object.get("description") {
        None => None,
        Some(Value::String(description)) => Some(description.clone()),
        Some(value) => return Err(expected_string(value)),
    };
    let item_order_mode = match object.get("itemOrderMode") {
        None => None,
        Some(value) => Some(order_mode(value)?),
    };
    Ok(NewWatchlist {
        name,
        description,
        item_order_mode,
    })
}

fn update_input(entry: &Value) -> Result<WatchlistChanges, String> {
    let object = entry
        .as_object()
        .ok_or_else(|| format!("Expected object, received {}", type_name(entry)))?;
    let watchlist_id = match object.get("watchlistId") {
        None => return Err("Required".into()),
        Some(Value::Number(number)) => number
            .as_i64()
            .ok_or_else(|| "Expected integer, received number".to_owned())?,
        Some(value) => return Err(format!("Expected number, received {}", type_name(value))),
    };
    if object.get("name").is_none()
        && object.get("description").is_none()
        && object.get("itemOrderMode").is_none()
    {
        return Err("No fields to update.".into());
    }
    let name = match object.get("name") {
        None => None,
        Some(Value::String(name)) => {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                return Err("Name is required".into());
            }
            Some(trimmed.to_owned())
        }
        Some(value) => return Err(expected_string(value)),
    };
    let description = match object.get("description") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(description)) => Some(Some(description.clone())),
        Some(value) => return Err(expected_string(value)),
    };
    let item_order_mode = match object.get("itemOrderMode") {
        None => None,
        Some(value) => Some(order_mode(value)?),
    };
    Ok(WatchlistChanges {
        watchlist_id,
        name,
        description,
        item_order_mode,
    })
}

fn required_integer(object: &Map<String, Value>, key: &str) -> Result<i64, String> {
    match object.get(key) {
        None => Err("Required".into()),
        Some(Value::Number(number)) => number
            .as_i64()
            .ok_or_else(|| "Expected integer, received number".to_owned()),
        Some(value) => Err(format!("Expected number, received {}", type_name(value))),
    }
}

fn edit_item_input(entry: &Value) -> Result<WatchlistItemChanges, String> {
    let object = entry
        .as_object()
        .ok_or_else(|| format!("Expected object, received {}", type_name(entry)))?;
    let watchlist_id = required_integer(object, "watchlistId")?;
    let item_id = required_integer(object, "watchlistItemId")?;

    let title = match object.get("title") {
        None => None,
        Some(Value::String(raw)) => {
            Some(ItemTitle::parse(raw).map_err(|error| error.message().to_owned())?)
        }
        Some(value) => return Err(expected_string(value)),
    };
    let release_date = match object.get("releaseDate") {
        None => FieldPatch::Keep,
        Some(Value::Null) => FieldPatch::Clear,
        Some(Value::String(raw)) => FieldPatch::Replace(
            ReleaseDate::parse(raw).map_err(|error| error.message().to_owned())?,
        ),
        Some(value) => return Err(expected_string(value)),
    };
    let poster_path = match object.get("posterImage") {
        None => FieldPatch::Keep,
        Some(Value::Null) => FieldPatch::Clear,
        Some(Value::String(raw)) => {
            FieldPatch::Replace(PosterPath::parse(raw).map_err(|error| error.message().to_owned())?)
        }
        Some(value) => return Err(expected_string(value)),
    };

    WatchlistItemChanges::new(watchlist_id, item_id, title, release_date, poster_path)
        .map_err(|error| error.message().to_owned())
}
