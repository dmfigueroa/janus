use super::super::{McpCallError, id_batch};
use super::envelopes::BatchEntry;
use super::fields::{
    PresentInteger, ShapeError, item_order_mode, object, present_bool, present_integer,
    present_nullable_integer, present_nullable_number, present_string, present_string_list,
    present_text, reorder_id,
};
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
            Self::Create | Self::Update | Self::Skip | Self::Delete => "Invalid watchlist input",
            Self::Reorder => "Invalid reorder input",
            Self::EditItems => "Invalid watchlist item edit input",
            Self::SetWatched => "Invalid watchlist item watched input",
        }
    }

    fn parse(self, entry: &Value) -> Result<Attempt, ShapeError> {
        match self {
            Self::Create => parse_create(entry),
            Self::Update => parse_update(entry),
            Self::Reorder => parse_reorder(entry),
            Self::EditItems => parse_edit(entry),
            Self::SetWatched => parse_watched(entry),
            Self::Skip => parse_skip_id(entry).map(Attempt::Skip),
            Self::Delete => Ok(match id_batch::parse_delete(entry) {
                Ok(watchlist_id) => Attempt::Delete(watchlist_id),
                Err((watchlist_id, message)) => Attempt::Rejected(
                    BatchEntry::failed("validation_error", message)
                        .with_raw_watchlist_id(watchlist_id),
                ),
            }),
        }
    }
}

pub(super) fn parse_entries(
    kind: BatchTool,
    entries: &[Value],
) -> Result<Vec<Attempt>, McpCallError> {
    entries
        .iter()
        .map(|entry| {
            kind.parse(entry)
                .map_err(|ShapeError| McpCallError::InvalidRequest(kind.invalid_message().into()))
        })
        .collect()
}

pub(super) enum Attempt {
    Create(NewWatchlist),
    Update(WatchlistChanges),
    Reorder { watchlist_id: i64, reorder: Reorder },
    Edit(WatchlistItemChanges),
    Watched(SetWatched),
    Skip(i64),
    Delete(i64),
    Rejected(BatchEntry),
}

fn parse_skip_id(entry: &Value) -> Result<i64, ShapeError> {
    match entry.as_i64() {
        Some(watchlist_id) if watchlist_id > 0 => Ok(watchlist_id),
        _ => Err(ShapeError),
    }
}

fn parse_create(entry: &Value) -> Result<Attempt, ShapeError> {
    let object = object(entry)?;
    let name = present_string(object, "name")?;
    let description = present_string(object, "description")?.map(str::to_owned);
    let item_order_mode = item_order_mode(object)?;
    let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) else {
        return Ok(Attempt::Rejected(BatchEntry::failed(
            "validation_error",
            "Name is required",
        )));
    };
    Ok(Attempt::Create(NewWatchlist {
        name: name.to_owned(),
        description,
        item_order_mode,
    }))
}

fn parse_update(entry: &Value) -> Result<Attempt, ShapeError> {
    let object = object(entry)?;
    let watchlist_field = present_integer(object, "watchlistId")?;
    let name = present_string(object, "name")?;
    let description = present_text(object, "description")?;
    let item_order_mode = item_order_mode(object)?;
    let echoed_watchlist_id = watchlist_field.required().ok();
    let invalid = |message| {
        Attempt::Rejected(
            BatchEntry::failed("validation_error", message).with_watchlist_id(echoed_watchlist_id),
        )
    };
    let watchlist_id = match watchlist_field.required() {
        Ok(watchlist_id) => watchlist_id,
        Err(message) => return Ok(invalid(message)),
    };
    if name.is_none() && description.is_keep() && item_order_mode.is_none() {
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
        FieldPatch::Keep => FieldPatch::Keep,
        FieldPatch::Clear => FieldPatch::Clear,
        FieldPatch::Replace(description) => FieldPatch::Replace(description.to_owned()),
    };
    Ok(Attempt::Update(WatchlistChanges {
        watchlist_id,
        name,
        description,
        item_order_mode,
    }))
}

fn parse_reorder(entry: &Value) -> Result<Attempt, ShapeError> {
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
    Ok(
        match (watchlist_id, moved_item_id, reference_item_id, position) {
            (Some(watchlist_id), Some(moved_item_id), Some(reference_item_id), Some(position)) => {
                Attempt::Reorder {
                    watchlist_id,
                    reorder: Reorder {
                        moved_item_id,
                        reference_item_id,
                        position,
                    },
                }
            }
            _ => Attempt::Rejected(
                BatchEntry::failed(
                    "validation_error",
                    "watchlistId, movedItemId, referenceItemId, and position are required.",
                )
                .with_watchlist_id(watchlist_id)
                .with_moved_item_id(moved_item_id)
                .with_reference_item_id(reference_item_id),
            ),
        },
    )
}

fn parse_edit(entry: &Value) -> Result<Attempt, ShapeError> {
    let object = object(entry)?;
    let watchlist_field = present_integer(object, "watchlistId")?;
    let item_field = present_integer(object, "watchlistItemId")?;
    let title = present_string(object, "title")?;
    let parent_title = present_text(object, "parentTitle")?;
    let authors = present_string_list(object, "authors")?;
    let season = present_nullable_integer(object, "season")?;
    let episode = present_text(object, "episode")?;
    let release_date = present_text(object, "releaseDate")?;
    let runtime = present_nullable_integer(object, "runtime")?;
    let vote_average = present_nullable_number(object, "voteAverage")?;
    let poster_path = present_text(object, "posterImage")?;
    let echoed_watchlist_id = watchlist_field.required().ok();
    let echoed_item_id = item_field.required().ok();
    let invalid = |message| {
        Attempt::Rejected(
            BatchEntry::failed("validation_error", message)
                .with_watchlist_id(echoed_watchlist_id)
                .with_watchlist_item_id(echoed_item_id),
        )
    };
    let watchlist_id = match watchlist_field.required() {
        Ok(watchlist_id) => watchlist_id,
        Err(message) => return Ok(invalid(message)),
    };
    let item_id = match item_field.required() {
        Ok(item_id) => item_id,
        Err(message) => return Ok(invalid(message)),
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
        Ok(changes) => Attempt::Edit(changes),
        Err(error) => invalid(error.message()),
    })
}

fn parse_watched(entry: &Value) -> Result<Attempt, ShapeError> {
    let object = object(entry)?;
    let item_field = present_integer(object, "watchlistItemId")?;
    let is_watched = present_bool(object, "isWatched")?;
    let update_watchlist_recency = present_bool(object, "updateWatchlistRecency")?;
    let item_id = item_field.required().ok();
    Ok(match (item_id, is_watched) {
        (Some(item_id), Some(is_watched)) => Attempt::Watched(SetWatched {
            item_id,
            is_watched,
            update_watchlist_recency: update_watchlist_recency.unwrap_or(true),
            expect_watchlist_id: None,
        }),
        (None, Some(_)) if matches!(item_field, PresentInteger::NotInteger) => {
            Attempt::Rejected(BatchEntry::failed("not_found", "Item not found."))
        }
        _ => Attempt::Rejected(
            BatchEntry::failed(
                "validation_error",
                "watchlistItemId and isWatched are required.",
            )
            .with_watchlist_item_id(item_id),
        ),
    })
}
