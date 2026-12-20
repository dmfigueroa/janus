//! Media search outcomes and destination choices shared by web and MCP.

mod dispatch;
pub mod web;

pub use dispatch::search_media;

use crate::features::watchlists::{ItemOrderMode, WatchlistRecord};
use std::borrow::Cow;

pub const EMPTY_QUERY_MESSAGE: &str = "Enter a search term to find media.";
pub const PROVIDER_UNAVAILABLE_MESSAGE: &str =
    "Search is temporarily unavailable for this media type. Please try again later.";
pub const DEPRECATED_MEDIA_MESSAGE: &str =
    "Anime and manga categories are deprecated while we revisit provider data quality.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchableMediaType {
    Movie,
    Tv,
    Game,
    Book,
    Comic,
    Anime,
    Manga,
}

impl SearchableMediaType {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "movie" => Self::Movie,
            "tv" => Self::Tv,
            "game" => Self::Game,
            "book" => Self::Book,
            "comic" => Self::Comic,
            "anime" => Self::Anime,
            "manga" => Self::Manga,
            _ => return None,
        })
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Tv => "tv",
            Self::Game => "game",
            Self::Book => "book",
            Self::Comic => "comic",
            Self::Anime => "anime",
            Self::Manga => "manga",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Movie => "Movies",
            Self::Tv => "TV",
            Self::Game => "Games",
            Self::Book => "Books",
            Self::Comic => "Comics",
            Self::Anime => "Anime",
            Self::Manga => "Manga",
        }
    }
    pub fn is_deprecated(self) -> bool {
        matches!(self, Self::Anime | Self::Manga)
    }
    pub fn tabs() -> &'static [Self] {
        &[Self::Movie, Self::Tv, Self::Game, Self::Book, Self::Comic]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaProvider {
    Tmdb,
    Rawg,
    GoogleBooks,
    Comicvine,
    Anilist,
}

impl MediaProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tmdb => "tmdb",
            Self::Rawg => "rawg",
            Self::GoogleBooks => "google_books",
            Self::Comicvine => "comicvine",
            Self::Anilist => "anilist",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UnifiedMedia {
    pub provider: MediaProvider,
    pub id: String,
    pub media_type: SearchableMediaType,
    pub title: String,
    pub release_date: Option<String>,
    pub year: Option<String>,
    pub overview: Option<String>,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub rating: Option<f64>,
    pub authors: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MediaSearchOutcome {
    Results {
        results: Vec<UnifiedMedia>,
        page: u32,
        total_pages: u32,
        total_results: u32,
    },
    EmptyQuery {
        page: u32,
    },
    DeprecatedMediaType {
        page: u32,
    },
    ProviderUnavailable {
        page: u32,
    },
}

impl MediaSearchOutcome {
    pub fn status(&self) -> &'static str {
        match self {
            Self::Results { .. } => "ok",
            Self::EmptyQuery { .. } => "empty_query",
            Self::DeprecatedMediaType { .. } => "deprecated_media_type",
            Self::ProviderUnavailable { .. } => "provider_unavailable",
        }
    }
    pub fn page(&self) -> u32 {
        match self {
            Self::Results { page, .. }
            | Self::EmptyQuery { page }
            | Self::DeprecatedMediaType { page }
            | Self::ProviderUnavailable { page } => *page,
        }
    }
    pub fn message(&self) -> Option<&'static str> {
        match self {
            Self::Results { .. } => None,
            Self::EmptyQuery { .. } => Some(EMPTY_QUERY_MESSAGE),
            Self::DeprecatedMediaType { .. } => Some(DEPRECATED_MEDIA_MESSAGE),
            Self::ProviderUnavailable { .. } => Some(PROVIDER_UNAVAILABLE_MESSAGE),
        }
    }
}

pub fn normalize_page(page: i64) -> u32 {
    if page < 1 {
        1
    } else {
        u32::try_from(page).unwrap_or(u32::MAX)
    }
}

pub fn local_rejection(
    query: &str,
    media_type: SearchableMediaType,
    page: u32,
) -> Option<MediaSearchOutcome> {
    if query.is_empty() {
        Some(MediaSearchOutcome::EmptyQuery { page })
    } else if media_type.is_deprecated() {
        Some(MediaSearchOutcome::DeprecatedMediaType { page })
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ListChoice {
    pub(crate) id: i64,
    pub(crate) name: String,
    pub(crate) custom: bool,
}

impl ListChoice {
    pub(crate) fn from_record(record: &WatchlistRecord) -> Self {
        Self {
            id: record.id,
            name: record.name.clone(),
            custom: record.item_order_mode == ItemOrderMode::Custom,
        }
    }
    pub(crate) fn is_selected(&self, selected_id: &Option<i64>) -> bool {
        *selected_id == Some(self.id)
    }
    pub(crate) fn is_anticipated(&self, anticipated_id: &Option<i64>) -> bool {
        *anticipated_id == Some(self.id)
    }
}

pub(crate) fn last_added_choices<'a>(
    records: impl IntoIterator<Item = &'a WatchlistRecord>,
) -> Vec<ListChoice> {
    let ts = |record: &'a WatchlistRecord| -> Cow<'a, str> {
        let raw = record
            .last_item_added_at
            .as_deref()
            .unwrap_or(&record.created_at)
            .trim();
        let trimmed = raw.strip_suffix('Z').unwrap_or(raw);
        if trimmed.contains('T') {
            Cow::Owned(trimmed.replace('T', " "))
        } else {
            Cow::Borrowed(trimmed)
        }
    };
    let mut ordered: Vec<_> = records.into_iter().collect();
    ordered.sort_by(|left, right| ts(right).cmp(&ts(left)).then(right.id.cmp(&left.id)));
    ordered.into_iter().map(ListChoice::from_record).collect()
}
