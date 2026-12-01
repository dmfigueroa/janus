//! MCP batch contracts: tools whose results are ordered per-entry outcomes.

use super::{McpCallError, object_schema, output_schema};
use crate::features::watchlists::{
    ItemOrderMode, Watchlists,
    reorder::{Reorder, ReorderOutcome, ReorderPosition},
    write::{
        FieldPatch, ItemTitle, NewWatchlist, PosterPath, ReleaseDate, SetWatched,
        SetWatchedOutcome, SkipOutcome, UpdateOutcome, WatchlistChanges, WatchlistItemChanges,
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
const SKIP_FIELDS: &[&str] = &["watchlistIds"];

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
    let attempts = parse_entries(contract.kind, entries)?;
    Ok(run_batch(lists, attempts).await)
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
    Skip,
}

impl BatchTool {
    fn entries(self) -> (&'static str, &'static str) {
        match self {
            Self::Create | Self::Update => ("watchlists", "watchlists must be a non-empty array"),
            Self::Reorder => ("reorders", "reorders must be a non-empty array"),
            Self::EditItems => ("edits", "edits must be a non-empty array"),
            Self::SetWatched => ("updates", "updates must be a non-empty array"),
            Self::Skip => ("watchlistIds", "watchlistIds must be a non-empty array"),
        }
    }

    fn invalid_message(self) -> &'static str {
        match self {
            Self::Create | Self::Update => "Invalid watchlist input",
            Self::Reorder => "Invalid reorder input",
            Self::EditItems => "Invalid watchlist item edit input",
            Self::SetWatched => "Invalid watchlist item watched input",
            Self::Skip => "Invalid watchlist input",
        }
    }

    fn parse(self, entry: &Value) -> Result<Attempt, ShapeError> {
        match self {
            Self::Create => parse_create(entry).map(Attempt::Create),
            Self::Update => parse_update(entry).map(Attempt::Update),
            Self::Reorder => parse_reorder(entry).map(Attempt::Reorder),
            Self::EditItems => parse_edit(entry).map(Attempt::Edit),
            Self::SetWatched => parse_watched(entry).map(Attempt::Watched),
            Self::Skip => parse_skip_id(entry).map(Attempt::Skip),
        }
    }
}

fn parse_entries(kind: BatchTool, entries: &[Value]) -> Result<Vec<Attempt>, McpCallError> {
    let mut attempts = Vec::with_capacity(entries.len());
    for entry in entries {
        match kind.parse(entry) {
            Ok(attempt) => attempts.push(attempt),
            Err(ShapeError) => {
                return Err(McpCallError::InvalidRequest(kind.invalid_message().into()));
            }
        }
    }
    Ok(attempts)
}

async fn run_batch(lists: &Watchlists, attempts: Vec<Attempt>) -> Value {
    let mut results = Vec::with_capacity(attempts.len());
    for (index, attempt) in attempts.into_iter().enumerate() {
        results.push(run_attempt(lists, attempt, index).await);
    }
    render(results)
}

async fn run_attempt(lists: &Watchlists, attempt: Attempt, index: usize) -> BatchEntry {
    match attempt {
        Attempt::Create(attempt) => create_entry(lists, attempt, index).await,
        Attempt::Update(attempt) => update_entry(lists, attempt, index).await,
        Attempt::Reorder(attempt) => reorder_entry(lists, attempt, index).await,
        Attempt::Edit(attempt) => edit_entry(lists, attempt, index).await,
        Attempt::Watched(attempt) => watched_entry(lists, attempt, index).await,
        Attempt::Skip(watchlist_id) => skip_entry(lists, watchlist_id, index).await,
    }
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

struct ShapeError;

enum Attempt {
    Create(CreateAttempt),
    Update(UpdateAttempt),
    Reorder(ReorderAttempt),
    Edit(EditAttempt),
    Watched(WatchedAttempt),
    Skip(i64),
}

enum CreateAttempt {
    Ready(NewWatchlist),
    Invalid(&'static str),
}

enum UpdateAttempt {
    Ready(WatchlistChanges),
    Invalid {
        watchlist_id: Option<i64>,
        message: &'static str,
    },
}

struct ReorderAttempt {
    watchlist_id: Option<i64>,
    moved_item_id: Option<i64>,
    reference_item_id: Option<i64>,
    reorder: Option<Reorder>,
}

enum EditAttempt {
    Ready(WatchlistItemChanges),
    Invalid {
        watchlist_id: Option<i64>,
        item_id: Option<i64>,
        message: &'static str,
    },
}

enum WatchedAttempt {
    Ready(SetWatched),
    NotFound,
    Invalid { item_id: Option<i64> },
}

#[derive(Clone, Copy)]
enum PresentInteger {
    Absent,
    Value(i64),
    NotInteger,
}

enum PresentText<'a> {
    Absent,
    Clear,
    Value(&'a str),
}

enum OptionalField<T> {
    Absent,
    Ready(T),
    Invalid(&'static str),
}

async fn create_entry(lists: &Watchlists, attempt: CreateAttempt, index: usize) -> BatchEntry {
    let input = match attempt {
        CreateAttempt::Ready(input) => input,
        CreateAttempt::Invalid(message) => {
            return BatchEntry::failed("validation_error", message);
        }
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

async fn update_entry(lists: &Watchlists, attempt: UpdateAttempt, index: usize) -> BatchEntry {
    let changes = match attempt {
        UpdateAttempt::Ready(changes) => changes,
        UpdateAttempt::Invalid {
            watchlist_id,
            message,
        } => {
            return with_optional_watchlist_id(
                BatchEntry::failed("validation_error", message),
                watchlist_id,
            );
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

async fn reorder_entry(lists: &Watchlists, attempt: ReorderAttempt, index: usize) -> BatchEntry {
    let ReorderAttempt {
        watchlist_id,
        moved_item_id,
        reference_item_id,
        reorder,
    } = attempt;
    let outcome = match (watchlist_id, reorder) {
        (Some(watchlist_id), Some(reorder)) => match lists.reorder(watchlist_id, reorder).await {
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
    let mut outcome = outcome;
    if let Some(watchlist_id) = watchlist_id {
        outcome = outcome.with_watchlist_id(watchlist_id);
    }
    if let Some(moved_item_id) = moved_item_id {
        outcome = outcome.with_moved_item_id(moved_item_id);
    }
    if let Some(reference_item_id) = reference_item_id {
        outcome = outcome.with_reference_item_id(reference_item_id);
    }
    outcome
}

async fn edit_entry(lists: &Watchlists, attempt: EditAttempt, index: usize) -> BatchEntry {
    let changes = match attempt {
        EditAttempt::Ready(changes) => changes,
        EditAttempt::Invalid {
            watchlist_id,
            item_id,
            message,
        } => {
            return with_edit_ids(
                BatchEntry::failed("validation_error", message),
                watchlist_id,
                item_id,
            );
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

async fn watched_entry(lists: &Watchlists, attempt: WatchedAttempt, index: usize) -> BatchEntry {
    let update = match attempt {
        WatchedAttempt::Ready(update) => update,
        WatchedAttempt::Invalid { item_id } => {
            return with_optional_item_id(
                BatchEntry::failed(
                    "validation_error",
                    "watchlistItemId and isWatched are required.",
                ),
                item_id,
            );
        }
        WatchedAttempt::NotFound => return BatchEntry::failed("not_found", "Item not found."),
    };
    let item_id = update.item_id;
    match lists.set_watched(update).await {
        Ok(SetWatchedOutcome::Updated { .. } | SetWatchedOutcome::Unchanged { .. }) => {
            BatchEntry::done("watched_updated", "Watchlist item watched state updated.")
                .with_watchlist_item_id(item_id)
        }
        Ok(SetWatchedOutcome::NotFound) => {
            BatchEntry::failed("not_found", "Item not found.").with_watchlist_item_id(item_id)
        }
        Err(error) => {
            eprintln!("MCP set watched failed for item {item_id}, batch entry {index}: {error}");
            internal_error()
        }
    }
}

async fn skip_entry(lists: &Watchlists, watchlist_id: i64, index: usize) -> BatchEntry {
    match lists.skip_watchlist(watchlist_id).await {
        Ok(SkipOutcome::Skipped) => {
            BatchEntry::done("skipped", "Watchlist skipped.").with_watchlist_id(watchlist_id)
        }
        Ok(SkipOutcome::NotFound) => {
            BatchEntry::failed("not_found", "Watchlist not found.").with_watchlist_id(watchlist_id)
        }
        Ok(SkipOutcome::Paused) => {
            BatchEntry::failed("validation_error", "Paused watchlists cannot be skipped.")
                .with_watchlist_id(watchlist_id)
        }
        Err(error) => {
            eprintln!("MCP skip failed for watchlist {watchlist_id}, batch entry {index}: {error}");
            internal_error()
        }
    }
}

fn parse_skip_id(entry: &Value) -> Result<i64, ShapeError> {
    match entry.as_i64() {
        Some(watchlist_id) if watchlist_id > 0 => Ok(watchlist_id),
        _ => Err(ShapeError),
    }
}

fn with_optional_watchlist_id(outcome: BatchEntry, watchlist_id: Option<i64>) -> BatchEntry {
    match watchlist_id {
        Some(watchlist_id) => outcome.with_watchlist_id(watchlist_id),
        None => outcome,
    }
}

fn with_optional_item_id(outcome: BatchEntry, item_id: Option<i64>) -> BatchEntry {
    match item_id {
        Some(item_id) => outcome.with_watchlist_item_id(item_id),
        None => outcome,
    }
}

fn with_edit_ids(
    outcome: BatchEntry,
    watchlist_id: Option<i64>,
    item_id: Option<i64>,
) -> BatchEntry {
    with_optional_item_id(with_optional_watchlist_id(outcome, watchlist_id), item_id)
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

    let mut skip = Tool::new(
        "skip_watchlists",
        "Skip watchlists",
        object_schema(
            json!({
                "watchlistIds": {
                    "type": "array",
                    "minItems": 1,
                    "items": {"type": "integer", "exclusiveMinimum": 0}
                }
            }),
            json!(["watchlistIds"]),
        ),
    );
    skip.title = Some("Skip watchlists".into());
    skip.description = Some("Skip one or more watchlists using Janus's existing recency behavior. Each requested watchlist is processed independently and returns an ordered result.".into());
    skip.output_schema = Some(write_output_schema());
    skip.annotations = Some(ToolAnnotations::new().read_only(false).destructive(false));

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
    ]
}

fn parse_create(entry: &Value) -> Result<CreateAttempt, ShapeError> {
    let object = object(entry)?;
    let name = present_string(object, "name")?;
    let description = present_string(object, "description")?.map(str::to_owned);
    let item_order_mode = item_order_mode(object)?;
    let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) else {
        return Ok(CreateAttempt::Invalid("Name is required"));
    };
    Ok(CreateAttempt::Ready(NewWatchlist {
        name: name.to_owned(),
        description,
        item_order_mode,
    }))
}

fn parse_update(entry: &Value) -> Result<UpdateAttempt, ShapeError> {
    let object = object(entry)?;
    let watchlist_field = present_integer(object, "watchlistId")?;
    let name = present_string(object, "name")?;
    let description = present_text(object, "description")?;
    let item_order_mode = item_order_mode(object)?;
    let echoed_watchlist_id = echoed_id(watchlist_field);
    let invalid = |message: &'static str| UpdateAttempt::Invalid {
        watchlist_id: echoed_watchlist_id,
        message,
    };
    let watchlist_id = match watchlist_field {
        PresentInteger::Value(watchlist_id) => watchlist_id,
        PresentInteger::Absent => return Ok(invalid("Required")),
        PresentInteger::NotInteger => return Ok(invalid("Expected integer, received number")),
    };
    if name.is_none() && matches!(description, PresentText::Absent) && item_order_mode.is_none() {
        return Ok(invalid("No fields to update."));
    }
    let name = match name {
        None => None,
        Some(name) => {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                return Ok(invalid("Name is required"));
            }
            Some(trimmed.to_owned())
        }
    };
    let description = match description {
        PresentText::Absent => None,
        PresentText::Clear => Some(None),
        PresentText::Value(description) => Some(Some(description.to_owned())),
    };
    Ok(UpdateAttempt::Ready(WatchlistChanges {
        watchlist_id,
        name,
        description,
        item_order_mode,
    }))
}

fn parse_reorder(entry: &Value) -> Result<ReorderAttempt, ShapeError> {
    let object = object(entry)?;
    let watchlist_id = reorder_id(object, "watchlistId")?;
    let moved_item_id = reorder_id(object, "movedItemId")?;
    let reference_item_id = reorder_id(object, "referenceItemId")?;
    let position = match object.get("position") {
        None => None,
        Some(Value::String(value)) => match value.as_str() {
            "before" => Some(ReorderPosition::Before),
            "after" => Some(ReorderPosition::After),
            _ => return Err(ShapeError),
        },
        Some(_) => return Err(ShapeError),
    };
    let reorder = match (moved_item_id, reference_item_id, position) {
        (Some(moved_item_id), Some(reference_item_id), Some(position)) => Some(Reorder {
            moved_item_id,
            reference_item_id,
            position,
        }),
        _ => None,
    };
    Ok(ReorderAttempt {
        watchlist_id,
        moved_item_id,
        reference_item_id,
        reorder,
    })
}

fn parse_edit(entry: &Value) -> Result<EditAttempt, ShapeError> {
    let object = object(entry)?;
    let watchlist_field = present_integer(object, "watchlistId")?;
    let item_field = present_integer(object, "watchlistItemId")?;
    let title = optional_title(object)?;
    let release_date = release_date_field(object)?;
    let poster_path = poster_field(object)?;
    let echoed_watchlist_id = echoed_id(watchlist_field);
    let echoed_item_id = echoed_id(item_field);
    let invalid = |message: &'static str| EditAttempt::Invalid {
        watchlist_id: echoed_watchlist_id,
        item_id: echoed_item_id,
        message,
    };
    let watchlist_id = match watchlist_field {
        PresentInteger::Value(watchlist_id) => watchlist_id,
        PresentInteger::Absent => return Ok(invalid("Required")),
        PresentInteger::NotInteger => return Ok(invalid("Expected integer, received number")),
    };
    let item_id = match item_field {
        PresentInteger::Value(item_id) => item_id,
        PresentInteger::Absent => return Ok(invalid("Required")),
        PresentInteger::NotInteger => return Ok(invalid("Expected integer, received number")),
    };
    let title = match title {
        OptionalField::Absent => None,
        OptionalField::Ready(title) => Some(title),
        OptionalField::Invalid(message) => return Ok(invalid(message)),
    };
    let release_date = match release_date {
        OptionalField::Ready(release_date) => release_date,
        OptionalField::Invalid(message) => return Ok(invalid(message)),
        OptionalField::Absent => FieldPatch::Keep,
    };
    let poster_path = match poster_path {
        OptionalField::Ready(poster_path) => poster_path,
        OptionalField::Invalid(message) => return Ok(invalid(message)),
        OptionalField::Absent => FieldPatch::Keep,
    };
    match WatchlistItemChanges::new(watchlist_id, item_id, title, release_date, poster_path) {
        Ok(changes) => Ok(EditAttempt::Ready(changes)),
        Err(error) => Ok(invalid(error.message())),
    }
}

fn parse_watched(entry: &Value) -> Result<WatchedAttempt, ShapeError> {
    let object = object(entry)?;
    let item_field = present_integer(object, "watchlistItemId")?;
    let is_watched = present_bool(object, "isWatched")?;
    let update_watchlist_recency = present_bool(object, "updateWatchlistRecency")?;
    let item_id = echoed_id(item_field);
    let Some(is_watched) = is_watched else {
        return Ok(WatchedAttempt::Invalid { item_id });
    };
    let Some(item_id) = item_id else {
        if matches!(item_field, PresentInteger::NotInteger) {
            return Ok(WatchedAttempt::NotFound);
        }
        return Ok(WatchedAttempt::Invalid { item_id: None });
    };
    Ok(WatchedAttempt::Ready(SetWatched {
        item_id,
        is_watched,
        update_watchlist_recency: update_watchlist_recency.unwrap_or(true),
        expect_watchlist_id: None,
    }))
}

fn object(entry: &Value) -> Result<&Map<String, Value>, ShapeError> {
    entry.as_object().ok_or(ShapeError)
}

fn echoed_id(field: PresentInteger) -> Option<i64> {
    match field {
        PresentInteger::Value(id) => Some(id),
        PresentInteger::Absent | PresentInteger::NotInteger => None,
    }
}

fn present_integer(object: &Map<String, Value>, key: &str) -> Result<PresentInteger, ShapeError> {
    match object.get(key) {
        None => Ok(PresentInteger::Absent),
        Some(Value::Number(number)) => Ok(match number.as_i64() {
            Some(value) => PresentInteger::Value(value),
            None => PresentInteger::NotInteger,
        }),
        Some(_) => Err(ShapeError),
    }
}

fn reorder_id(object: &Map<String, Value>, key: &str) -> Result<Option<i64>, ShapeError> {
    match object.get(key) {
        None => Ok(None),
        Some(value) => value.as_i64().map(Some).ok_or(ShapeError),
    }
}

fn present_string<'a>(
    object: &'a Map<String, Value>,
    key: &str,
) -> Result<Option<&'a str>, ShapeError> {
    match object.get(key) {
        None => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        Some(_) => Err(ShapeError),
    }
}

fn present_text<'a>(
    object: &'a Map<String, Value>,
    key: &str,
) -> Result<PresentText<'a>, ShapeError> {
    match object.get(key) {
        None => Ok(PresentText::Absent),
        Some(Value::Null) => Ok(PresentText::Clear),
        Some(Value::String(value)) => Ok(PresentText::Value(value)),
        Some(_) => Err(ShapeError),
    }
}

fn present_bool(object: &Map<String, Value>, key: &str) -> Result<Option<bool>, ShapeError> {
    match object.get(key) {
        None => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(ShapeError),
    }
}

fn item_order_mode(object: &Map<String, Value>) -> Result<Option<ItemOrderMode>, ShapeError> {
    match object.get("itemOrderMode") {
        None => Ok(None),
        Some(Value::String(value)) => ItemOrderMode::parse(value).map(Some).ok_or(ShapeError),
        Some(_) => Err(ShapeError),
    }
}

fn optional_title(object: &Map<String, Value>) -> Result<OptionalField<ItemTitle>, ShapeError> {
    match present_string(object, "title")? {
        None => Ok(OptionalField::Absent),
        Some(value) => match ItemTitle::parse(value) {
            Ok(title) => Ok(OptionalField::Ready(title)),
            Err(error) => Ok(OptionalField::Invalid(error.message())),
        },
    }
}

fn release_date_field(
    object: &Map<String, Value>,
) -> Result<OptionalField<FieldPatch<ReleaseDate>>, ShapeError> {
    match present_text(object, "releaseDate")? {
        PresentText::Absent => Ok(OptionalField::Ready(FieldPatch::Keep)),
        PresentText::Clear => Ok(OptionalField::Ready(FieldPatch::Clear)),
        PresentText::Value(value) => match ReleaseDate::parse(value) {
            Ok(date) => Ok(OptionalField::Ready(FieldPatch::Replace(date))),
            Err(error) => Ok(OptionalField::Invalid(error.message())),
        },
    }
}

fn poster_field(
    object: &Map<String, Value>,
) -> Result<OptionalField<FieldPatch<PosterPath>>, ShapeError> {
    match present_text(object, "posterImage")? {
        PresentText::Absent => Ok(OptionalField::Ready(FieldPatch::Keep)),
        PresentText::Clear => Ok(OptionalField::Ready(FieldPatch::Clear)),
        PresentText::Value(value) => match PosterPath::parse(value) {
            Ok(path) => Ok(OptionalField::Ready(FieldPatch::Replace(path))),
            Err(error) => Ok(OptionalField::Invalid(error.message())),
        },
    }
}
