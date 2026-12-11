use super::media_comic;
use crate::features::watchlists::addition::{
    CustomItemAddition, CustomItemKind, CustomMediaType, InsertionIntent, InsertionPosition,
    MediaAddition,
};
use crate::features::watchlists::{ItemTitle, ReleaseDate};
use crate::integrations::{google_books, rawg};
use serde_json::{Map, Value};

const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

pub fn parse_addition(entry: &Map<String, Value>) -> Result<MediaAddition, String> {
    let watchlist_id = positive_int(entry.get("watchlistId")).ok_or("Invalid media addition.")?;
    let provider = entry
        .get("provider")
        .and_then(Value::as_str)
        .ok_or("Invalid media addition.")?;
    let provider_id = entry
        .get("providerId")
        .and_then(Value::as_str)
        .ok_or("Invalid media addition.")?;
    let media_type = entry
        .get("mediaType")
        .and_then(Value::as_str)
        .ok_or("Invalid media addition.")?;
    // Checked after provider ids so a bad id still fails before a bad anchor.
    let insertion = insertion_intent(entry);
    match (provider, media_type) {
        ("tmdb", "movie") => Ok(MediaAddition::movie(
            watchlist_id,
            tmdb_numeric_id(provider_id)?,
            insertion?,
        )),
        ("tmdb", "tv") => Ok(MediaAddition::television(
            watchlist_id,
            tmdb_numeric_id(provider_id)?,
            String::new(),
            insertion?,
        )),
        ("tmdb", "episode") => {
            let (show_id, show_title) = parent_show(entry)?;
            Ok(MediaAddition::episode(
                watchlist_id,
                tmdb_numeric_id(provider_id)?,
                show_id,
                show_title,
                insertion?,
            ))
        }
        ("rawg", "game") => Ok(MediaAddition::game(
            watchlist_id,
            rawg::validate_id(provider_id)
                .map_err(str::to_owned)?
                .to_owned(),
            insertion?,
        )),
        ("google_books", "book") => Ok(MediaAddition::book(
            watchlist_id,
            google_books::validate_id(provider_id)
                .map_err(str::to_owned)?
                .to_owned(),
            insertion?,
        )),
        ("comicvine", "comic" | "comic_issue") => {
            media_comic::parse(entry, watchlist_id, provider_id, media_type, insertion)
        }
        ("anilist", "anime" | "manga") => {
            required_provider_id(provider_id)?;
            Ok(MediaAddition::deprecated(watchlist_id, insertion?))
        }
        _ => Err("Invalid media addition.".into()),
    }
}

fn insertion_intent(entry: &Map<String, Value>) -> Result<Option<InsertionIntent>, String> {
    let position = match entry.get("insertionPosition") {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) => Some(
            InsertionPosition::parse(value).ok_or_else(|| "Invalid media addition.".to_owned())?,
        ),
        Some(_) => return Err("Invalid media addition.".into()),
    };
    let reference_item_id = match entry.get("referenceItemId") {
        None | Some(Value::Null) => None,
        Some(value) => Some(positive_int(Some(value)).ok_or("Invalid media addition.")?),
    };
    if position.is_some_and(InsertionPosition::is_anchor) && reference_item_id.is_none() {
        return Err(
            "referenceItemId is required when insertionPosition is before or after.".into(),
        );
    }
    if !position.is_some_and(InsertionPosition::is_anchor) && reference_item_id.is_some() {
        return Err(
            "referenceItemId may only be set when insertionPosition is before or after.".into(),
        );
    }
    InsertionIntent::from_parts(position, reference_item_id).map_err(str::to_owned)
}

fn required_provider_id(provider_id: &str) -> Result<(), String> {
    if provider_id.trim().is_empty() {
        Err("Provider ID is required.".into())
    } else {
        Ok(())
    }
}

fn tmdb_numeric_id(provider_id: &str) -> Result<u64, String> {
    if provider_id.is_empty() || !provider_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("Provider ID must be a TMDB numeric ID.".into());
    }
    provider_id
        .parse()
        .map_err(|_| "Provider ID must be a TMDB numeric ID.".to_owned())
}

fn parent_show(entry: &Map<String, Value>) -> Result<(u64, Option<String>), String> {
    let parent = entry.get("parent").and_then(Value::as_object);
    let Some(provider_id) = parent
        .and_then(|parent| parent.get("providerId"))
        .and_then(Value::as_str)
    else {
        return Err("Parent provider ID must be a TMDB numeric ID.".into());
    };
    let trimmed = provider_id.trim();
    let numeric = trimmed.strip_prefix("tmdb:").unwrap_or(trimmed);
    if numeric.is_empty() || !numeric.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("Parent provider ID must be a TMDB numeric ID.".into());
    }
    let show_id: u64 = numeric
        .parse()
        .map_err(|_| "Parent provider ID must be a positive safe integer.".to_owned())?;
    if show_id == 0 || show_id > MAX_SAFE_INTEGER {
        return Err("Parent provider ID must be a positive safe integer.".into());
    }
    let title = parent
        .and_then(|parent| parent.get("title"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(str::to_owned);
    Ok((show_id, title))
}

pub(super) fn positive_int(value: Option<&Value>) -> Option<i64> {
    let number = value?.as_i64()?;
    (number > 0).then_some(number)
}

pub fn parse_custom_addition(entry: &Map<String, Value>) -> Result<CustomItemAddition, String> {
    let watchlist_id =
        positive_int(entry.get("watchlistId")).ok_or("Invalid custom item addition.")?;
    let raw_title = entry
        .get("title")
        .and_then(Value::as_str)
        .ok_or("Invalid custom item addition.")?;
    let title = ItemTitle::parse(raw_title).map_err(|error| error.message().to_owned())?;
    let media_type = entry
        .get("mediaType")
        .and_then(Value::as_str)
        .and_then(CustomMediaType::parse)
        .ok_or("Invalid custom item addition.")?;
    let year = optional_release_date(entry, "year")?;
    let release_date = optional_release_date(entry, "releaseDate")?;
    let parent_title = optional_non_empty(entry, "parentTitle", "Series title is required.")?;
    let episode = optional_non_empty(entry, "episode", "Episode label is required.")?;
    let insertion = insertion_intent_with_message(entry, "Invalid custom item addition.")?;
    let kind = match media_type {
        CustomMediaType::Movie => CustomItemKind::Movie,
        CustomMediaType::Book => CustomItemKind::Book,
        CustomMediaType::Game => CustomItemKind::Game,
        CustomMediaType::Comic => CustomItemKind::Comic,
        CustomMediaType::Tv => CustomItemKind::UnsupportedTelevision,
        CustomMediaType::Episode => CustomItemKind::Episode {
            parent_title: parent_title.ok_or("Series title is required.")?,
            episode: episode.ok_or("Episode label is required.")?,
        },
    };
    Ok(CustomItemAddition {
        watchlist_id,
        title,
        kind,
        release_date: release_date.or(year),
        draft_id: None,
        insertion,
    })
}

fn optional_release_date(
    entry: &Map<String, Value>,
    key: &str,
) -> Result<Option<ReleaseDate>, String> {
    let Some(value) = entry.get(key) else {
        return Ok(None);
    };
    let text = value.as_str().ok_or("Invalid custom item addition.")?;
    ReleaseDate::parse(text)
        .map(Some)
        .map_err(|error| error.message().to_owned())
}

fn optional_non_empty(
    entry: &Map<String, Value>,
    key: &str,
    empty_message: &str,
) -> Result<Option<String>, String> {
    let Some(value) = entry.get(key) else {
        return Ok(None);
    };
    let text = value.as_str().ok_or("Invalid custom item addition.")?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(empty_message.to_owned());
    }
    Ok(Some(trimmed.to_owned()))
}

fn insertion_intent_with_message(
    entry: &Map<String, Value>,
    invalid_message: &str,
) -> Result<Option<InsertionIntent>, String> {
    let position = match entry.get("insertionPosition") {
        None => None,
        Some(Value::String(value)) => {
            Some(InsertionPosition::parse(value).ok_or_else(|| invalid_message.to_owned())?)
        }
        Some(_) => return Err(invalid_message.to_owned()),
    };
    let reference_item_id = match entry.get("referenceItemId") {
        None => None,
        Some(value) => Some(positive_int(Some(value)).ok_or(invalid_message)?),
    };
    if position.is_some_and(InsertionPosition::is_anchor) && reference_item_id.is_none() {
        return Err(
            "referenceItemId is required when insertionPosition is before or after.".into(),
        );
    }
    if !position.is_some_and(InsertionPosition::is_anchor) && reference_item_id.is_some() {
        return Err(
            "referenceItemId may only be set when insertionPosition is before or after.".into(),
        );
    }
    InsertionIntent::from_parts(position, reference_item_id).map_err(str::to_owned)
}
