use super::super::parse::parse_insertion;
use crate::features::watchlists::addition::{
    ComicParent, CustomItemAddition, CustomItemKind, CustomMediaType, InsertionIntent,
    MediaAddition,
};
use crate::features::watchlists::{ItemTitle, ReleaseDate};
use crate::integrations::{comicvine, google_books, rawg};
use serde_json::{Map, Value};

const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

pub fn parse_addition(entry: &Map<String, Value>) -> Result<MediaAddition, String> {
    let invalid = "Invalid media addition.";
    let watchlist_id = entry
        .get("watchlistId")
        .and_then(Value::as_i64)
        .filter(|id| *id > 0)
        .ok_or(invalid)?;
    let provider = entry
        .get("provider")
        .and_then(Value::as_str)
        .ok_or(invalid)?;
    let provider_id = entry
        .get("providerId")
        .and_then(Value::as_str)
        .ok_or(invalid)?;
    let media_type = entry
        .get("mediaType")
        .and_then(Value::as_str)
        .ok_or(invalid)?;
    // Checked after provider ids so a bad id fails before a bad anchor.
    let insertion = parse_insertion(entry, "insertionPosition", true, invalid, false);
    match (provider, media_type) {
        ("tmdb", "movie") => Ok(MediaAddition::Movie {
            watchlist_id,
            tmdb_id: tmdb_numeric_id(provider_id)?,
            insertion: insertion?,
        }),
        ("tmdb", "tv") => Ok(MediaAddition::Television {
            watchlist_id,
            show_id: tmdb_numeric_id(provider_id)?,
            title: String::new(),
            insertion: insertion?,
        }),
        ("tmdb", "episode") => {
            let (show_id, show_title) = parent_show(entry)?;
            Ok(MediaAddition::Episode {
                watchlist_id,
                episode_id: tmdb_numeric_id(provider_id)?,
                show_id,
                show_title,
                insertion: insertion?,
            })
        }
        ("rawg", "game") => Ok(MediaAddition::Game {
            watchlist_id,
            rawg_id: rawg::validate_id(provider_id)?.to_owned(),
            insertion: insertion?,
        }),
        ("google_books", "book") => Ok(MediaAddition::Book {
            watchlist_id,
            google_books_id: google_books::validate_id(provider_id)?.to_owned(),
            insertion: insertion?,
        }),
        ("comicvine", "comic" | "comic_issue") => {
            parse_comic(entry, watchlist_id, provider_id, media_type, insertion)
        }
        ("anilist", "anime" | "manga") => {
            if provider_id.trim().is_empty() {
                return Err("Provider ID is required.".into());
            }
            Ok(MediaAddition::Deprecated {
                watchlist_id,
                insertion: insertion?,
            })
        }
        _ => Err(invalid.into()),
    }
}

fn parse_comic(
    entry: &Map<String, Value>,
    watchlist_id: i64,
    provider_id: &str,
    media_type: &str,
    insertion: Result<Option<InsertionIntent>, String>,
) -> Result<MediaAddition, String> {
    let id = comicvine::validate_id(provider_id)?.to_owned();
    let parent = match entry.get("parent") {
        None | Some(Value::Null) => None,
        Some(Value::Object(parent)) => Some(ComicParent {
            provider_id: optional_trimmed(parent, "providerId")?,
            title: optional_trimmed(parent, "title")?,
        }),
        Some(_) => return Err("Invalid media addition.".into()),
    };
    if media_type == "comic" && parent.as_ref().is_none_or(|p| p.provider_id.is_none()) {
        Ok(MediaAddition::ComicVolume {
            watchlist_id,
            volume_id: id,
            title: String::new(),
            insertion: insertion?,
        })
    } else {
        Ok(MediaAddition::ComicIssue {
            watchlist_id,
            issue_id: id,
            parent,
            insertion: insertion?,
        })
    }
}

fn optional_trimmed(map: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => {
            Ok((!value.trim().is_empty()).then(|| value.trim().to_owned()))
        }
        Some(_) => Err("Invalid media addition.".into()),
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
    let provider_id = parent
        .and_then(|p| p.get("providerId"))
        .and_then(Value::as_str)
        .ok_or("Parent provider ID must be a TMDB numeric ID.")?;
    let trimmed = provider_id.trim();
    let numeric = trimmed.strip_prefix("tmdb:").unwrap_or(trimmed);
    if numeric.is_empty() || !numeric.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("Parent provider ID must be a TMDB numeric ID.".into());
    }
    let show_id = numeric
        .parse::<u64>()
        .ok()
        .filter(|&id| id > 0 && id <= MAX_SAFE_INTEGER)
        .ok_or("Parent provider ID must be a positive safe integer.")?;
    let title = parent
        .and_then(|p| p.get("title"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned);
    Ok((show_id, title))
}

pub fn parse_custom_addition(entry: &Map<String, Value>) -> Result<CustomItemAddition, String> {
    let invalid = "Invalid custom item addition.";
    let watchlist_id = entry
        .get("watchlistId")
        .and_then(Value::as_i64)
        .filter(|id| *id > 0)
        .ok_or(invalid)?;
    let title = ItemTitle::parse(entry.get("title").and_then(Value::as_str).ok_or(invalid)?)
        .map_err(|e| e.message().to_owned())?;
    let media_type = entry
        .get("mediaType")
        .and_then(Value::as_str)
        .and_then(CustomMediaType::parse)
        .ok_or(invalid)?;
    let date = |key| {
        entry
            .get(key)
            .map(|v| {
                ReleaseDate::parse(v.as_str().ok_or(invalid)?).map_err(|e| e.message().to_owned())
            })
            .transpose()
    };
    let non_empty = |key, empty: &str| {
        entry
            .get(key)
            .map(|v| {
                let trimmed = v.as_str().ok_or_else(|| invalid.to_owned())?.trim();
                if trimmed.is_empty() {
                    Err(empty.to_owned())
                } else {
                    Ok(trimmed.to_owned())
                }
            })
            .transpose()
    };
    let (year, release_date) = (date("year")?, date("releaseDate")?);
    let parent_title = non_empty("parentTitle", "Series title is required.")?;
    let episode = non_empty("episode", "Episode label is required.")?;
    let insertion = parse_insertion(entry, "insertionPosition", false, invalid, false)?;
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
