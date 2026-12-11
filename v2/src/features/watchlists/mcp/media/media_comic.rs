//! ComicVine addition parsing for the MCP edge.
//!
//! A `comic` entry without a parent volume expands the volume. With a parent
//! provider ID it adds that one issue, and a `comic_issue` entry always adds one.

use crate::features::watchlists::addition::{ComicParent, InsertionIntent, MediaAddition};
use crate::integrations::comicvine;
use serde_json::{Map, Value};

pub(super) fn parse(
    entry: &Map<String, Value>,
    watchlist_id: i64,
    provider_id: &str,
    media_type: &str,
    insertion: Result<Option<InsertionIntent>, String>,
) -> Result<MediaAddition, String> {
    // Apply `insertion` only after the ComicVine id and parent parse, so those
    // failures stay ahead of anchor failures.
    let id = comicvine::validate_id(provider_id)
        .map_err(str::to_owned)?
        .to_owned();
    if media_type == "comic" {
        return match comic_parent(entry)? {
            Some(parent) if parent.provider_id.is_some() => Ok(MediaAddition::comic_issue(
                watchlist_id,
                id,
                Some(parent),
                insertion?,
            )),
            _ => Ok(MediaAddition::comic_volume(
                watchlist_id,
                id,
                String::new(),
                insertion?,
            )),
        };
    }
    Ok(MediaAddition::comic_issue(
        watchlist_id,
        id,
        comic_parent(entry)?,
        insertion?,
    ))
}

fn comic_parent(entry: &Map<String, Value>) -> Result<Option<ComicParent>, String> {
    let parent = match entry.get("parent") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Object(parent)) => parent,
        Some(_) => return Err("Invalid media addition.".into()),
    };
    let provider_id = match parent.get("providerId") {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) => non_empty_trimmed(value),
        Some(_) => return Err("Invalid media addition.".into()),
    };
    let title = match parent.get("title") {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) => non_empty_trimmed(value),
        Some(_) => return Err("Invalid media addition.".into()),
    };
    Ok(Some(ComicParent { provider_id, title }))
}

fn non_empty_trimmed(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}
