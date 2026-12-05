use super::super::{McpCallError, id_batch};
use super::fields::{
    OptionalField, PresentInteger, PresentText, ShapeError, echoed_id, item_order_mode, object,
    optional_title, poster_field, present_bool, present_integer, present_string, present_text,
    release_date_field, reorder_id,
};
use crate::features::watchlists::{
    item_metadata::{FieldPatch, WatchlistItemChanges},
    reorder::{Reorder, ReorderPosition},
    write::{NewWatchlist, SetWatched, WatchlistChanges},
};
use serde_json::Value;

#[derive(Clone, Copy)]
pub(in crate::features::watchlists::mcp) enum BatchTool {
    Create,
    Update,
    Reorder,
    EditItems,
    SetWatched,
    Skip,
    Delete,
}

impl BatchTool {
    pub(super) fn entries(self) -> (&'static str, &'static str) {
        match self {
            Self::Create | Self::Update => ("watchlists", "watchlists must be a non-empty array"),
            Self::Reorder => ("reorders", "reorders must be a non-empty array"),
            Self::EditItems => ("edits", "edits must be a non-empty array"),
            Self::SetWatched => ("updates", "updates must be a non-empty array"),
            Self::Skip | Self::Delete => ("watchlistIds", "watchlistIds must be a non-empty array"),
        }
    }

    pub(super) fn invalid_message(self) -> &'static str {
        match self {
            Self::Create | Self::Update => "Invalid watchlist input",
            Self::Reorder => "Invalid reorder input",
            Self::EditItems => "Invalid watchlist item edit input",
            Self::SetWatched => "Invalid watchlist item watched input",
            Self::Skip | Self::Delete => "Invalid watchlist input",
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
            Self::Delete => Ok(Attempt::Delete(id_batch::parse_delete(entry))),
        }
    }
}

pub(super) fn parse_entries(
    kind: BatchTool,
    entries: &[Value],
) -> Result<Vec<Attempt>, McpCallError> {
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

pub(super) enum Attempt {
    Create(CreateAttempt),
    Update(UpdateAttempt),
    Reorder(ReorderAttempt),
    Edit(EditAttempt),
    Watched(WatchedAttempt),
    Skip(i64),
    Delete(id_batch::DeleteAttempt),
}

pub(super) enum CreateAttempt {
    Ready(NewWatchlist),
    Invalid(&'static str),
}

pub(super) enum UpdateAttempt {
    Ready(WatchlistChanges),
    Invalid {
        watchlist_id: Option<i64>,
        message: &'static str,
    },
}

pub(super) struct ReorderAttempt {
    pub(super) watchlist_id: Option<i64>,
    pub(super) moved_item_id: Option<i64>,
    pub(super) reference_item_id: Option<i64>,
    pub(super) reorder: Option<Reorder>,
}

pub(super) enum EditAttempt {
    Ready(WatchlistItemChanges),
    Invalid {
        watchlist_id: Option<i64>,
        item_id: Option<i64>,
        message: &'static str,
    },
}

pub(super) enum WatchedAttempt {
    Ready(SetWatched),
    NotFound,
    Invalid { item_id: Option<i64> },
}

fn parse_skip_id(entry: &Value) -> Result<i64, ShapeError> {
    match entry.as_i64() {
        Some(watchlist_id) if watchlist_id > 0 => Ok(watchlist_id),
        _ => Err(ShapeError),
    }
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
