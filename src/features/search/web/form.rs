use crate::features::watchlists::addition::{
    CustomItemAddition, CustomItemKind, CustomMediaType, InsertionIntent, InsertionPosition,
    MediaAddition, WatchlistWriteResult, WriteFailure,
};
use crate::features::watchlists::{ItemTitle, ReleaseDate};
use crate::integrations::{comicvine, google_books, rawg};
use serde::{Deserialize, Deserializer};

pub(super) fn deserialize_optional_i64<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<String>::deserialize(deserializer)?;
    match value.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(text) => text
            .parse::<i64>()
            .map(Some)
            .map_err(serde::de::Error::custom),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AddForm {
    pub(super) watchlist_id: i64,
    pub(super) provider: String,
    #[serde(default)]
    pub(super) provider_id: String,
    pub(super) media_type: String,
    #[serde(default)]
    pub(super) title: String,
    #[serde(default)]
    pub(super) year: String,
    #[serde(default)]
    pub(super) release_date: String,
    #[serde(default)]
    pub(super) parent_title: String,
    #[serde(default)]
    pub(super) episode: String,
    #[serde(default)]
    pub(super) insertion_position: String,
    #[serde(default)]
    pub(super) reference_item_id: Option<i64>,
    #[serde(default)]
    pub(super) quick_add: bool,
}

pub(super) fn normalize_creatable_media_type(value: &str) -> Option<&'static str> {
    match value.trim() {
        "" | "movie" => Some("movie"),
        "tv" => Some("tv"),
        "book" => Some("book"),
        "game" => Some("game"),
        "comic" => Some("comic"),
        _ => None,
    }
}

pub(super) fn parse_custom_web_addition(
    form: AddForm,
) -> Result<CustomItemAddition, WatchlistWriteResult> {
    if form.watchlist_id <= 0 {
        return Err(validation("Invalid custom item addition."));
    }
    let title = ItemTitle::parse(&form.title).map_err(|error| validation(error.message()))?;
    let media_type = CustomMediaType::parse(form.media_type.trim())
        .ok_or_else(|| validation("Invalid custom item addition."))?;
    let year = parse_optional_release_date(&form.year)?;
    let release_date = parse_optional_release_date(&form.release_date)?;
    let position =
        parse_position_with_message(&form.insertion_position, "Invalid custom item addition.")?;
    let reference_item_id = match form.reference_item_id {
        Some(id) if id <= 0 => return Err(validation("Invalid custom item addition.")),
        other => other,
    };
    if position.is_some_and(InsertionPosition::is_anchor) && reference_item_id.is_none() {
        return Err(validation(
            "referenceItemId is required when insertionPosition is before or after.",
        ));
    }
    if !position.is_some_and(InsertionPosition::is_anchor) && reference_item_id.is_some() {
        return Err(validation(
            "referenceItemId may only be set when insertionPosition is before or after.",
        ));
    }
    let parent_title = non_empty_trimmed(&form.parent_title);
    let episode = non_empty_trimmed(&form.episode);
    let kind = match media_type {
        CustomMediaType::Movie => CustomItemKind::Movie,
        CustomMediaType::Book => CustomItemKind::Book,
        CustomMediaType::Game => CustomItemKind::Game,
        CustomMediaType::Comic => CustomItemKind::Comic,
        CustomMediaType::Tv => CustomItemKind::UnsupportedTelevision,
        CustomMediaType::Episode => CustomItemKind::Episode {
            parent_title: parent_title.ok_or_else(|| validation("Series title is required."))?,
            episode: episode.ok_or_else(|| validation("Episode label is required."))?,
        },
    };
    Ok(CustomItemAddition {
        watchlist_id: form.watchlist_id,
        title,
        kind,
        release_date: release_date.or(year),
        draft_id: non_empty_trimmed(&form.provider_id),
        insertion: InsertionIntent::from_parts(position, reference_item_id).map_err(validation)?,
    })
}

fn parse_optional_release_date(value: &str) -> Result<Option<ReleaseDate>, WatchlistWriteResult> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    ReleaseDate::parse(trimmed)
        .map(Some)
        .map_err(|error| validation(error.message()))
}

fn non_empty_trimmed(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

pub(super) fn parse_addition(form: AddForm) -> Result<MediaAddition, WatchlistWriteResult> {
    if form.watchlist_id <= 0 {
        return Err(validation("Invalid media addition."));
    }
    let insertion = InsertionIntent::from_parts(parse_position(&form.insertion_position)?, None)
        .map_err(|message| WatchlistWriteResult::failed(WriteFailure::InvalidReference, message));
    let provider = form.provider.as_str();
    let media_type = form.media_type.as_str();
    match (provider, media_type) {
        ("tmdb", "movie") => Ok(MediaAddition::movie(
            form.watchlist_id,
            tmdb_id(&form.provider_id)?,
            insertion?,
        )),
        ("tmdb", "tv") => Ok(MediaAddition::television(
            form.watchlist_id,
            tmdb_id(&form.provider_id)?,
            form.title,
            insertion?,
        )),
        ("rawg", "game") => Ok(MediaAddition::game(
            form.watchlist_id,
            valid_rawg_id(&form.provider_id)?,
            insertion?,
        )),
        ("google_books", "book") => Ok(MediaAddition::book(
            form.watchlist_id,
            valid_google_books_id(&form.provider_id)?,
            insertion?,
        )),
        ("comicvine", "comic") => Ok(MediaAddition::comic_volume(
            form.watchlist_id,
            valid_comicvine_id(&form.provider_id)?,
            form.title,
            insertion?,
        )),
        ("comicvine", "comic_issue") => Ok(MediaAddition::comic_issue(
            form.watchlist_id,
            valid_comicvine_id(&form.provider_id)?,
            None,
            insertion?,
        )),
        ("anilist", "anime" | "manga") => {
            required_id(&form.provider_id)?;
            Ok(MediaAddition::deprecated(form.watchlist_id, insertion?))
        }
        _ => Err(validation("Invalid media addition.")),
    }
}

fn parse_position(value: &str) -> Result<Option<InsertionPosition>, WatchlistWriteResult> {
    parse_position_with_message(value, "Invalid media addition.")
}

fn parse_position_with_message(
    value: &str,
    message: &str,
) -> Result<Option<InsertionPosition>, WatchlistWriteResult> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    InsertionPosition::parse(trimmed)
        .map(Some)
        .ok_or_else(|| validation(message))
}

fn tmdb_id(value: &str) -> Result<u64, WatchlistWriteResult> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(validation("Provider ID must be a TMDB numeric ID."));
    }
    value
        .parse()
        .map_err(|_| validation("Provider ID must be a TMDB numeric ID."))
}

fn required_id(value: &str) -> Result<(), WatchlistWriteResult> {
    if value.trim().is_empty() {
        Err(validation("Provider ID is required."))
    } else {
        Ok(())
    }
}

fn valid_rawg_id(value: &str) -> Result<String, WatchlistWriteResult> {
    valid_provider_id(rawg::validate_id(value))
}

fn valid_google_books_id(value: &str) -> Result<String, WatchlistWriteResult> {
    valid_provider_id(google_books::validate_id(value))
}

fn valid_comicvine_id(value: &str) -> Result<String, WatchlistWriteResult> {
    valid_provider_id(comicvine::validate_id(value))
}

fn valid_provider_id(result: Result<&str, &'static str>) -> Result<String, WatchlistWriteResult> {
    result.map(str::to_owned).map_err(validation)
}

pub(super) fn validation(message: &str) -> WatchlistWriteResult {
    WatchlistWriteResult::failed(WriteFailure::ValidationError, message)
}
