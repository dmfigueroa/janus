use crate::features::watchlists::{
    ItemTitle, ReleaseDate,
    addition::{
        CustomItemAddition, CustomItemKind, CustomMediaType, InsertionIntent, InsertionPosition,
        MediaAddition, WatchlistWriteResult, WriteFailure,
    },
};
use crate::integrations::{comicvine, google_books, rawg};
use serde::{Deserialize, Deserializer};

pub(super) fn deserialize_optional_i64<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<i64>, D::Error> {
    match Option::<String>::deserialize(deserializer)?
        .as_deref()
        .map(str::trim)
    {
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

pub(super) fn build_custom_kind(
    media_type: CustomMediaType,
    parent_title: Option<String>,
    episode: Option<String>,
) -> Result<CustomItemKind, WatchlistWriteResult> {
    Ok(match media_type {
        CustomMediaType::Movie => CustomItemKind::Movie,
        CustomMediaType::Book => CustomItemKind::Book,
        CustomMediaType::Game => CustomItemKind::Game,
        CustomMediaType::Comic => CustomItemKind::Comic,
        CustomMediaType::Tv => CustomItemKind::UnsupportedTelevision,
        CustomMediaType::Episode => CustomItemKind::Episode {
            parent_title: parent_title.ok_or_else(|| validation("Series title is required."))?,
            episode: episode.ok_or_else(|| validation("Episode label is required."))?,
        },
    })
}

pub(super) fn parse_custom_web_addition(
    form: AddForm,
) -> Result<CustomItemAddition, WatchlistWriteResult> {
    let invalid = "Invalid custom item addition.";
    if form.watchlist_id <= 0 {
        return Err(validation(invalid));
    }
    let title = ItemTitle::parse(&form.title).map_err(|e| validation(e.message()))?;
    let media_type =
        CustomMediaType::parse(form.media_type.trim()).ok_or_else(|| validation(invalid))?;
    let parse_date = |raw: &str| match raw.trim() {
        "" => Ok(None),
        s => ReleaseDate::parse(s)
            .map(Some)
            .map_err(|e| validation(e.message())),
    };
    let (year, release_date) = (parse_date(&form.year)?, parse_date(&form.release_date)?);
    let position = parse_position(&form.insertion_position, invalid)?;
    let reference = match form.reference_item_id {
        Some(id) if id <= 0 => return Err(validation(invalid)),
        other => other,
    };
    match (
        position.is_some_and(InsertionPosition::is_anchor),
        reference,
    ) {
        (true, None) => {
            return Err(validation(
                "referenceItemId is required when insertionPosition is before or after.",
            ));
        }
        (false, Some(_)) => {
            return Err(validation(
                "referenceItemId may only be set when insertionPosition is before or after.",
            ));
        }
        _ => {}
    }
    let trim_opt = |raw: &str| (!raw.trim().is_empty()).then(|| raw.trim().to_owned());
    let kind = build_custom_kind(
        media_type,
        trim_opt(&form.parent_title),
        trim_opt(&form.episode),
    )?;
    Ok(CustomItemAddition {
        watchlist_id: form.watchlist_id,
        title,
        kind,
        release_date: release_date.or(year),
        draft_id: trim_opt(&form.provider_id),
        insertion: InsertionIntent::from_parts(position, reference).map_err(validation)?,
    })
}

pub(super) fn parse_addition(form: AddForm) -> Result<MediaAddition, WatchlistWriteResult> {
    if form.watchlist_id <= 0 {
        return Err(validation("Invalid media addition."));
    }
    let insertion = InsertionIntent::from_parts(
        parse_position(&form.insertion_position, "Invalid media addition.")?,
        None,
    )
    .map_err(|msg| WatchlistWriteResult::failed(WriteFailure::InvalidReference, msg));
    let tmdb_id = || -> Result<u64, WatchlistWriteResult> {
        if form.provider_id.is_empty() || !form.provider_id.bytes().all(|b| b.is_ascii_digit()) {
            return Err(validation("Provider ID must be a TMDB numeric ID."));
        }
        form.provider_id
            .parse()
            .map_err(|_| validation("Provider ID must be a TMDB numeric ID."))
    };
    let valid_id = |res: Result<&str, &'static str>| res.map(str::to_owned).map_err(validation);
    let watchlist_id = form.watchlist_id;
    match (form.provider.as_str(), form.media_type.as_str()) {
        ("tmdb", "movie") => Ok(MediaAddition::Movie {
            watchlist_id,
            tmdb_id: tmdb_id()?,
            insertion: insertion?,
        }),
        ("tmdb", "tv") => Ok(MediaAddition::Television {
            watchlist_id,
            show_id: tmdb_id()?,
            title: form.title,
            insertion: insertion?,
        }),
        ("rawg", "game") => Ok(MediaAddition::Game {
            watchlist_id,
            rawg_id: valid_id(rawg::validate_id(&form.provider_id))?,
            insertion: insertion?,
        }),
        ("google_books", "book") => Ok(MediaAddition::Book {
            watchlist_id,
            google_books_id: valid_id(google_books::validate_id(&form.provider_id))?,
            insertion: insertion?,
        }),
        ("comicvine", "comic") => Ok(MediaAddition::ComicVolume {
            watchlist_id,
            volume_id: valid_id(comicvine::validate_id(&form.provider_id))?,
            title: form.title,
            insertion: insertion?,
        }),
        ("comicvine", "comic_issue") => Ok(MediaAddition::ComicIssue {
            watchlist_id,
            issue_id: valid_id(comicvine::validate_id(&form.provider_id))?,
            parent: None,
            insertion: insertion?,
        }),
        ("anilist", "anime" | "manga") => {
            if form.provider_id.trim().is_empty() {
                return Err(validation("Provider ID is required."));
            }
            Ok(MediaAddition::Deprecated {
                watchlist_id,
                insertion: insertion?,
            })
        }
        _ => Err(validation("Invalid media addition.")),
    }
}

pub(super) fn parse_position(
    value: &str,
    message: &str,
) -> Result<Option<InsertionPosition>, WatchlistWriteResult> {
    match value.trim() {
        "" => Ok(None),
        trimmed => InsertionPosition::parse(trimmed)
            .map(Some)
            .ok_or_else(|| validation(message)),
    }
}

pub(super) fn validation(message: &str) -> WatchlistWriteResult {
    WatchlistWriteResult::failed(WriteFailure::ValidationError, message)
}
