use super::super::McpCallError;
use super::super::parse::{
    PresentInteger, ShapeError, field_patch, item_order_mode, present, present_integer,
    zod_positive_int,
};
use super::BatchEntry;
use crate::features::watchlists::{
    FieldPatch,
    item_metadata::{
        EpisodeLabel, ItemAuthors, ItemFieldUpdates, ItemTitle, ParentTitle, PosterPath,
        ReleaseDate, RuntimeMinutes, SeasonNumber, VoteAverage, WatchlistItemChanges,
    },
    reorder::{Reorder, ReorderPosition},
    write::{NewWatchlist, SetWatched, WatchlistChanges},
};
use serde_json::Value;

#[derive(Clone, Copy)]
pub(super) enum BatchTool {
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
            Self::Create | Self::Update | Self::Skip | Self::Delete => "Invalid watchlist input",
            Self::Reorder => "Invalid reorder input",
            Self::EditItems => "Invalid watchlist item edit input",
            Self::SetWatched => "Invalid watchlist item watched input",
        }
    }
}

pub(super) enum Attempt {
    Create(NewWatchlist),
    Update(WatchlistChanges),
    Reorder { watchlist_id: i64, reorder: Reorder },
    Edit(WatchlistItemChanges),
    Watched(SetWatched),
    Skip(i64),
    Delete(i64),
}

pub(super) fn parse_entries(
    kind: BatchTool,
    entries: &[Value],
) -> Result<Vec<Result<Attempt, BatchEntry>>, McpCallError> {
    entries
        .iter()
        .map(|entry| {
            parse_one(kind, entry)
                .map_err(|ShapeError| McpCallError::InvalidRequest(kind.invalid_message().into()))
        })
        .collect()
}

fn parse_one(kind: BatchTool, entry: &Value) -> Result<Result<Attempt, BatchEntry>, ShapeError> {
    match kind {
        BatchTool::Create => parse_create(entry),
        BatchTool::Update => parse_update(entry),
        BatchTool::Reorder => parse_reorder(entry),
        BatchTool::EditItems => parse_edit(entry),
        BatchTool::SetWatched => parse_watched(entry),
        BatchTool::Skip => entry
            .as_i64()
            .filter(|id| *id > 0)
            .map(|id| Ok(Attempt::Skip(id)))
            .ok_or(ShapeError),
        BatchTool::Delete => Ok(match zod_positive_int(entry) {
            Ok(watchlist_id) => Ok(Attempt::Delete(watchlist_id)),
            Err(message) => Err(BatchEntry::failed("validation_error", message)
                .with_raw_watchlist_id(entry.as_number().cloned())),
        }),
    }
}

fn parse_create(entry: &Value) -> Result<Result<Attempt, BatchEntry>, ShapeError> {
    let object = entry.as_object().ok_or(ShapeError)?;
    let name = present(object, "name", Value::as_str)?;
    let description = present(object, "description", Value::as_str)?.map(str::to_owned);
    let item_order_mode = item_order_mode(object)?;
    let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) else {
        return Ok(Err(BatchEntry::failed(
            "validation_error",
            "Name is required",
        )));
    };
    Ok(Ok(Attempt::Create(NewWatchlist {
        name: name.to_owned(),
        description,
        item_order_mode,
    })))
}

fn parse_update(entry: &Value) -> Result<Result<Attempt, BatchEntry>, ShapeError> {
    let object = entry.as_object().ok_or(ShapeError)?;
    let watchlist_field = present_integer(object, "watchlistId")?;
    let name = present(object, "name", Value::as_str)?;
    let description = field_patch(object, "description", Value::as_str)?;
    let item_order_mode = item_order_mode(object)?;
    let echoed_id = watchlist_field.required().ok();
    let invalid =
        |message| Err(BatchEntry::failed("validation_error", message).with_watchlist_id(echoed_id));
    let watchlist_id = match watchlist_field.required() {
        Ok(id) => id,
        Err(message) => return Ok(invalid(message)),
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
    Ok(Ok(Attempt::Update(WatchlistChanges {
        watchlist_id,
        name,
        description,
        item_order_mode,
    })))
}

fn parse_reorder(entry: &Value) -> Result<Result<Attempt, BatchEntry>, ShapeError> {
    let object = entry.as_object().ok_or(ShapeError)?;
    let watchlist_id = present(object, "watchlistId", Value::as_i64)?;
    let moved_item_id = present(object, "movedItemId", Value::as_i64)?;
    let reference_item_id = present(object, "referenceItemId", Value::as_i64)?;
    let position = present(object, "position", |value| match value.as_str() {
        Some("before") => Some(ReorderPosition::Before),
        Some("after") => Some(ReorderPosition::After),
        _ => None,
    })?;
    Ok(
        match (watchlist_id, moved_item_id, reference_item_id, position) {
            (Some(watchlist_id), Some(moved_item_id), Some(reference_item_id), Some(position)) => {
                Ok(Attempt::Reorder {
                    watchlist_id,
                    reorder: Reorder {
                        moved_item_id,
                        reference_item_id,
                        position,
                    },
                })
            }
            _ => Err(BatchEntry::failed(
                "validation_error",
                "watchlistId, movedItemId, referenceItemId, and position are required.",
            )
            .with_watchlist_id(watchlist_id)
            .with_moved_item_id(moved_item_id)
            .with_reference_item_id(reference_item_id)),
        },
    )
}

fn parse_edit(entry: &Value) -> Result<Result<Attempt, BatchEntry>, ShapeError> {
    let object = entry.as_object().ok_or(ShapeError)?;
    let watchlist_field = present_integer(object, "watchlistId")?;
    let item_field = present_integer(object, "watchlistItemId")?;
    let title = present(object, "title", Value::as_str)?;
    let parent_title = field_patch(object, "parentTitle", Value::as_str)?;
    let authors = field_patch(object, "authors", |value| {
        value
            .as_array()?
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
    })?;
    let season = field_patch(object, "season", Value::as_i64)?;
    let episode = field_patch(object, "episode", Value::as_str)?;
    let release_date = field_patch(object, "releaseDate", Value::as_str)?;
    let runtime = field_patch(object, "runtime", Value::as_i64)?;
    let vote_average = field_patch(object, "voteAverage", Value::as_f64)?;
    let poster_path = field_patch(object, "posterImage", Value::as_str)?;
    let echoed_watchlist = watchlist_field.required().ok();
    let echoed_item = item_field.required().ok();
    let invalid = |message| {
        Err(BatchEntry::failed("validation_error", message)
            .with_watchlist_id(echoed_watchlist)
            .with_watchlist_item_id(echoed_item))
    };
    let (Ok(watchlist_id), Ok(item_id)) = (watchlist_field.required(), item_field.required())
    else {
        return Ok(invalid(
            watchlist_field
                .required()
                .and(item_field.required())
                .err()
                .unwrap_or("Required"),
        ));
    };
    let changes = (|| {
        let updates = ItemFieldUpdates {
            title: title.map(ItemTitle::parse).transpose()?,
            parent_title: parent_title.try_map(ParentTitle::parse)?,
            authors: authors.try_map(ItemAuthors::parse_list)?,
            season: season.try_map(SeasonNumber::parse_i64)?,
            episode: episode.try_map(EpisodeLabel::parse)?,
            release_date: release_date.try_map(ReleaseDate::parse)?,
            runtime: runtime.try_map(RuntimeMinutes::parse_i64)?,
            vote_average: vote_average.try_map(VoteAverage::parse_f64)?,
            poster_path: poster_path.try_map(PosterPath::parse)?,
        };
        WatchlistItemChanges::new(watchlist_id, item_id, updates)
    })();
    Ok(match changes {
        Ok(changes) => Ok(Attempt::Edit(changes)),
        Err(error) => invalid(error.message()),
    })
}

fn parse_watched(entry: &Value) -> Result<Result<Attempt, BatchEntry>, ShapeError> {
    let object = entry.as_object().ok_or(ShapeError)?;
    let item_field = present_integer(object, "watchlistItemId")?;
    let is_watched = present(object, "isWatched", Value::as_bool)?;
    let update_watchlist_recency = present(object, "updateWatchlistRecency", Value::as_bool)?;
    let item_id = item_field.required().ok();
    Ok(match (item_id, is_watched) {
        (Some(item_id), Some(is_watched)) => Ok(Attempt::Watched(SetWatched {
            item_id,
            is_watched,
            update_watchlist_recency: update_watchlist_recency.unwrap_or(true),
            expect_watchlist_id: None,
        })),
        (None, Some(_)) if matches!(item_field, PresentInteger::NotInteger) => {
            Err(BatchEntry::failed("not_found", "Item not found."))
        }
        _ => Err(BatchEntry::failed(
            "validation_error",
            "watchlistItemId and isWatched are required.",
        )
        .with_watchlist_item_id(item_id)),
    })
}
