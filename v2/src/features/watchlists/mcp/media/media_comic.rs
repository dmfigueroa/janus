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
) -> Result<MediaAddition, String> {
    let id = comicvine::validate_id(provider_id)
        .map_err(str::to_owned)?
        .to_owned();
    let insertion = InsertionIntent {
        position: None,
        reference_item_id: None,
    };
    if media_type == "comic" {
        return match comic_parent(entry)? {
            Some(parent) if parent.provider_id.is_some() => Ok(MediaAddition::ComicIssue {
                watchlist_id,
                issue_id: id,
                parent: Some(parent),
                insertion,
            }),
            _ => Ok(MediaAddition::ComicVolume {
                watchlist_id,
                volume_id: id,
                title: String::new(),
                insertion,
            }),
        };
    }
    Ok(MediaAddition::ComicIssue {
        watchlist_id,
        issue_id: id,
        parent: comic_parent(entry)?,
        insertion,
    })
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
