use super::{McpCallError, common::*};
use crate::features::watchlists::{
    DeleteOutcome, FieldPatch, SkipOutcome, Watchlists,
    item_metadata::{
        EpisodeLabel, ItemAuthors, ItemFieldUpdates, ItemTitle, ParentTitle, PosterPath, ReleaseDate, RuntimeMinutes,
        SeasonNumber, VoteAverage, WatchlistItemChanges, edit_watchlist_item_in,
    },
    lifecycle::skip_watchlist_in,
    reorder::{Reorder, ReorderOutcome, ReorderPosition, reorder_in},
    write::{
        NewWatchlist, SetWatched, SetWatchedOutcome, UpdateOutcome, WatchlistChanges, create_watchlist_in,
        delete_watchlist_in, set_watched_in, update_watchlist_in,
    },
};
use rmcp::model::Tool;
use sea_orm::ConnectionTrait;
use serde::Serialize;
use serde_json::{Map, Number, Value, json};
use std::{collections::HashSet, sync::LazyLock};

#[derive(Clone, Copy)]
enum BatchTool {
    Create,
    Update,
    Reorder,
    EditItems,
    SetWatched,
    Skip,
    Delete,
}
impl BatchTool {
    fn entries(self) -> (&'static str, &'static str) {
        match self {
            Self::Create | Self::Update => ("watchlists", "watchlists must be a non-empty array"),
            Self::Reorder => ("reorders", "reorders must be a non-empty array"),
            Self::EditItems => ("edits", "edits must be a non-empty array"),
            Self::SetWatched => ("updates", "updates must be a non-empty array"),
            Self::Skip | Self::Delete => ("watchlistIds", "watchlistIds must be a non-empty array"),
        }
    }
    fn invalid_message(self) -> &'static str {
        match self {
            Self::Create | Self::Update | Self::Skip | Self::Delete => "Invalid watchlist input",
            Self::Reorder => "Invalid reorder input",
            Self::EditItems => "Invalid watchlist item edit input",
            Self::SetWatched => "Invalid watchlist item watched input",
        }
    }
}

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
        ("watchlist", req_obj(json!({"id": n(), "name": s(), "description": ns(), "itemOrderMode": order}))),
    ]);
    let id_input = batch_in("watchlistIds", json!({"type": "integer", "exclusiveMinimum": 0}));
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
    ].into_iter().map(|(name, title, description, input, out, annotations, accepted, kind)| Contract {
        name, tool: build_tool(name, title, description, input, out, annotations), accepted, kind,
    }).collect()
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
        Self { success: true, code, message: message.into(), ..Self::default() }
    }
    pub fn failed(code: &'static str, message: impl Into<String>) -> Self {
        Self { success: false, code, message: message.into(), ..Self::default() }
    }
    pub fn is_success(&self) -> bool {
        self.success
    }
    pub fn with_watchlist_id(self, watchlist_id: impl Into<Option<i64>>) -> Self {
        self.with_raw_watchlist_id(watchlist_id.into().map(Number::from))
    }
    fn with_raw_watchlist_id(mut self, watchlist_id: Option<Number>) -> Self {
        self.watchlist_id = watchlist_id;
        self
    }
    pub fn with_watchlist_item_id(mut self, value: impl Into<Option<i64>>) -> Self {
        self.watchlist_item_id = value.into();
        self
    }
    pub fn with_moved_item_id(mut self, value: impl Into<Option<i64>>) -> Self {
        self.moved_item_id = value.into();
        self
    }
    pub fn with_reference_item_id(mut self, value: impl Into<Option<i64>>) -> Self {
        self.reference_item_id = value.into();
        self
    }
    pub fn with_watchlist(mut self, watchlist: CreatedWatchlist) -> Self {
        self.watchlist = Some(Box::new(watchlist));
        self
    }
}

pub fn render(entries: Vec<BatchEntry>) -> Value {
    let results = entries.into_iter().enumerate().map(|(index, outcome)| IndexedResult { index, outcome }).collect();
    serde_json::to_value(BatchEnvelope { results }).expect("batch response serializes")
}
pub fn internal_error() -> BatchEntry {
    BatchEntry::failed("internal_error", INTERNAL_ERROR_MESSAGE)
}

enum Attempt {
    Create(NewWatchlist),
    Update(WatchlistChanges),
    Reorder { watchlist_id: i64, reorder: Reorder },
    Edit(WatchlistItemChanges),
    Watched(SetWatched),
    Skip(i64),
    Delete(i64),
}

pub(super) async fn call(
    lists: &Watchlists,
    contract: &Contract,
    mut arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    arguments.retain(|key, _| contract.accepted.contains(&key.as_str()));
    let (key, empty_message) = contract.kind.entries();
    let entries = non_empty_array(&arguments, key, empty_message)?;
    let attempts = entries
        .iter()
        .map(|entry| {
            parse_one(contract.kind, entry)
                .map_err(|ShapeError| McpCallError::InvalidRequest(contract.kind.invalid_message().into()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let results = run_transactional_batch(
        lists,
        "batch",
        attempts,
        |transaction, index, attempt, touched| Box::pin(run_attempt(transaction, attempt, index, touched)),
        |_| internal_error(),
        |_, entry| {
            if entry.is_success() {
                *entry = internal_error();
            }
        },
    )
    .await;
    Ok(render(results))
}

fn parse_one(kind: BatchTool, entry: &Value) -> Result<Result<Attempt, BatchEntry>, ShapeError> {
    match kind {
        BatchTool::Create => {
            let object = entry.as_object().ok_or(ShapeError)?;
            let (name, description, item_order_mode) = (
                present(object, "name", Value::as_str)?,
                present(object, "description", Value::as_str)?.map(str::to_owned),
                item_order_mode(object)?,
            );
            let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) else {
                return Ok(Err(BatchEntry::failed("validation_error", "Name is required")));
            };
            Ok(Ok(Attempt::Create(NewWatchlist { name: name.to_owned(), description, item_order_mode })))
        }
        BatchTool::Update => {
            let object = entry.as_object().ok_or(ShapeError)?;
            let (watchlist_field, name, description, item_order_mode) = (
                present_integer(object, "watchlistId")?,
                present(object, "name", Value::as_str)?,
                field_patch(object, "description", Value::as_str)?,
                item_order_mode(object)?,
            );
            let invalid = |message| {
                Err(BatchEntry::failed("validation_error", message).with_watchlist_id(watchlist_field.required().ok()))
            };
            let watchlist_id = match watchlist_field.required() {
                Ok(id) => id,
                Err(msg) => return Ok(invalid(msg)),
            };
            if name.is_none() && description.is_keep() && item_order_mode.is_none() {
                return Ok(invalid("No fields to update."));
            }
            let name = match name {
                None => None,
                Some(value) if value.trim().is_empty() => return Ok(invalid("Name is required")),
                Some(value) => Some(value.trim().to_owned()),
            };
            let description = match description {
                FieldPatch::Keep => FieldPatch::Keep,
                FieldPatch::Clear => FieldPatch::Clear,
                FieldPatch::Replace(text) => FieldPatch::Replace(text.to_owned()),
            };
            Ok(Ok(Attempt::Update(WatchlistChanges { watchlist_id, name, description, item_order_mode })))
        }
        BatchTool::Reorder => {
            let object = entry.as_object().ok_or(ShapeError)?;
            let (watchlist_id, moved_item_id, reference_item_id) = (
                present(object, "watchlistId", Value::as_i64)?,
                present(object, "movedItemId", Value::as_i64)?,
                present(object, "referenceItemId", Value::as_i64)?,
            );
            let position = present(object, "position", |value| match value.as_str() {
                Some("before") => Some(ReorderPosition::Before),
                Some("after") => Some(ReorderPosition::After),
                _ => None,
            })?;
            Ok(match (watchlist_id, moved_item_id, reference_item_id, position) {
                (Some(watchlist_id), Some(moved_item_id), Some(reference_item_id), Some(position)) => {
                    Ok(Attempt::Reorder {
                        watchlist_id,
                        reorder: Reorder { moved_item_id, reference_item_id, position },
                    })
                }
                _ => Err(BatchEntry::failed(
                    "validation_error",
                    "watchlistId, movedItemId, referenceItemId, and position are required.",
                )
                .with_watchlist_id(watchlist_id)
                .with_moved_item_id(moved_item_id)
                .with_reference_item_id(reference_item_id)),
            })
        }
        BatchTool::EditItems => parse_edit(entry),
        BatchTool::SetWatched => {
            let object = entry.as_object().ok_or(ShapeError)?;
            let (item_field, is_watched, recency) = (
                present_integer(object, "watchlistItemId")?,
                present(object, "isWatched", Value::as_bool)?,
                present(object, "updateWatchlistRecency", Value::as_bool)?,
            );
            let item_id = item_field.required().ok();
            Ok(match (item_id, is_watched) {
                (Some(item_id), Some(is_watched)) => Ok(Attempt::Watched(SetWatched {
                    item_id,
                    is_watched,
                    update_watchlist_recency: recency.unwrap_or(true),
                    expect_watchlist_id: None,
                })),
                (None, Some(_)) if matches!(item_field, PresentInteger::NotInteger) => {
                    Err(BatchEntry::failed("not_found", "Item not found."))
                }
                _ => Err(BatchEntry::failed("validation_error", "watchlistItemId and isWatched are required.")
                    .with_watchlist_item_id(item_id)),
            })
        }
        BatchTool::Skip => entry.as_i64().filter(|id| *id > 0).map(|id| Ok(Attempt::Skip(id))).ok_or(ShapeError),
        BatchTool::Delete => Ok(match zod_positive_int(entry) {
            Ok(watchlist_id) => Ok(Attempt::Delete(watchlist_id)),
            Err(message) => {
                Err(BatchEntry::failed("validation_error", message).with_raw_watchlist_id(entry.as_number().cloned()))
            }
        }),
    }
}

fn parse_edit(entry: &Value) -> Result<Result<Attempt, BatchEntry>, ShapeError> {
    let object = entry.as_object().ok_or(ShapeError)?;
    let (watchlist_field, item_field) =
        (present_integer(object, "watchlistId")?, present_integer(object, "watchlistItemId")?);
    let title = present(object, "title", Value::as_str)?;
    let parent_title = field_patch(object, "parentTitle", Value::as_str)?;
    let authors = field_patch(object, "authors", |value| {
        value.as_array()?.iter().map(|item| item.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>()
    })?;
    let season = field_patch(object, "season", Value::as_i64)?;
    let episode = field_patch(object, "episode", Value::as_str)?;
    let release_date = field_patch(object, "releaseDate", Value::as_str)?;
    let runtime = field_patch(object, "runtime", Value::as_i64)?;
    let vote_average = field_patch(object, "voteAverage", Value::as_f64)?;
    let poster_path = field_patch(object, "posterImage", Value::as_str)?;
    let invalid = |message| {
        Err(BatchEntry::failed("validation_error", message)
            .with_watchlist_id(watchlist_field.required().ok())
            .with_watchlist_item_id(item_field.required().ok()))
    };
    let (Ok(watchlist_id), Ok(item_id)) = (watchlist_field.required(), item_field.required()) else {
        return Ok(invalid(watchlist_field.required().and(item_field.required()).err().unwrap_or("Required")));
    };
    let changes = (|| {
        WatchlistItemChanges::new(
            watchlist_id,
            item_id,
            ItemFieldUpdates {
                title: title.map(ItemTitle::parse).transpose()?,
                parent_title: parent_title.try_map(ParentTitle::parse)?,
                authors: authors.try_map(ItemAuthors::parse_list)?,
                season: season.try_map(SeasonNumber::parse_i64)?,
                episode: episode.try_map(EpisodeLabel::parse)?,
                release_date: release_date.try_map(ReleaseDate::parse)?,
                runtime: runtime.try_map(RuntimeMinutes::parse_i64)?,
                vote_average: vote_average.try_map(VoteAverage::parse_f64)?,
                poster_path: poster_path.try_map(PosterPath::parse)?,
            },
        )
    })();
    Ok(match changes {
        Ok(changes) => Ok(Attempt::Edit(changes)),
        Err(error) => invalid(error.message()),
    })
}

fn log_internal(context: &str, index: usize, error: impl std::fmt::Display) -> BatchEntry {
    eprintln!("MCP {context} failed for batch entry {index}: {error}");
    internal_error()
}

async fn run_attempt<C: ConnectionTrait>(
    connection: &C,
    attempt: Attempt,
    index: usize,
    touched: &mut HashSet<i64>,
) -> BatchEntry {
    match attempt {
        Attempt::Create(input) => match create_watchlist_in(connection, input).await {
            Ok(w) => BatchEntry::done("created", "Watchlist created.").with_watchlist(CreatedWatchlist {
                id: w.id,
                name: w.name,
                description: w.description,
                item_order_mode: w.item_order_mode.as_str(),
            }),
            Err(error) => log_internal("create", index, error),
        },
        Attempt::Update(changes) => {
            let id = changes.watchlist_id;
            match update_watchlist_in(connection, changes).await {
                Ok(UpdateOutcome::Updated) => {
                    touched.insert(id);
                    BatchEntry::done("updated", "Watchlist updated.")
                }
                Ok(UpdateOutcome::NotFound) => BatchEntry::failed("not_found", "Watchlist not found."),
                Err(error) => return log_internal("update", index, error),
            }
            .with_watchlist_id(id)
        }
        Attempt::Reorder { watchlist_id, reorder } => {
            let (moved_id, ref_id) = (reorder.moved_item_id, reorder.reference_item_id);
            match reorder_in(connection, watchlist_id, reorder).await {
                Ok(ReorderOutcome::Reordered) => {
                    touched.insert(watchlist_id);
                    BatchEntry::done("reordered", "Watchlist items reordered.")
                }
                Ok(ReorderOutcome::Rejected(failure)) => BatchEntry::failed(failure.code(), failure.message()),
                Err(error) => return log_internal("reorder", index, error),
            }
            .with_watchlist_id(watchlist_id)
            .with_moved_item_id(moved_id)
            .with_reference_item_id(ref_id)
        }
        Attempt::Edit(changes) => {
            let (watchlist_id, item_id) = (changes.watchlist_id(), changes.item_id());
            match edit_watchlist_item_in(connection, changes).await {
                Ok(UpdateOutcome::Updated) => {
                    touched.insert(watchlist_id);
                    BatchEntry::done("edited", "Watchlist item edited.")
                }
                Ok(UpdateOutcome::NotFound) => BatchEntry::failed("not_found", "Watchlist item not found."),
                Err(error) => return log_internal("edit", index, error),
            }
            .with_watchlist_id(watchlist_id)
            .with_watchlist_item_id(item_id)
        }
        Attempt::Watched(update) => {
            let item_id = update.item_id;
            match set_watched_in(connection, update).await {
                Ok(SetWatchedOutcome::Updated { watchlist_id }) => {
                    touched.insert(watchlist_id);
                    BatchEntry::done("watched_updated", "Watchlist item watched state updated.")
                }
                Ok(SetWatchedOutcome::Unchanged { .. }) => {
                    BatchEntry::done("watched_updated", "Watchlist item watched state updated.")
                }
                Ok(SetWatchedOutcome::NotFound) => BatchEntry::failed("not_found", "Item not found."),
                Err(error) => return log_internal("set watched", index, error),
            }
            .with_watchlist_item_id(item_id)
        }
        Attempt::Skip(id) => match skip_watchlist_in(connection, id).await {
            Ok(SkipOutcome::Skipped) => {
                touched.insert(id);
                BatchEntry::done("skipped", "Watchlist skipped.")
            }
            Ok(SkipOutcome::NotFound) => BatchEntry::failed("not_found", "Watchlist not found."),
            Ok(SkipOutcome::Paused) => BatchEntry::failed("validation_error", "Paused watchlists cannot be skipped."),
            Err(error) => return log_internal("skip", index, error),
        }
        .with_watchlist_id(id),
        Attempt::Delete(id) => match delete_watchlist_in(connection, id).await {
            Ok(DeleteOutcome::Deleted) => BatchEntry::done("deleted", "Watchlist deleted."),
            Ok(DeleteOutcome::NotFound) => BatchEntry::failed("not_found", "Watchlist not found."),
            Err(error) => return log_internal("delete", index, error),
        }
        .with_watchlist_id(id),
    }
}
