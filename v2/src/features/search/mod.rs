//! Media search outcomes shared by the web page and `search_media`.
//!
//! Query and page normalization, deprecated categories, and the four outcome
//! statuses live here. Provider HTTP stays in `integrations::tmdb`. Only movie
//! and television call TMDB. Game, book, and comic stay unavailable until their
//! providers are ported.

use crate::integrations::tmdb::{TmdbCatalog, TmdbFailure, TmdbKind, TmdbSearchHit};

pub mod web;

mod destination;

/// Shown when the trimmed query is empty. No provider is contacted.
pub const EMPTY_QUERY_MESSAGE: &str = "Enter a search term to find media.";

/// Shown when a provider cannot answer, including kinds this slice does not call.
pub const PROVIDER_UNAVAILABLE_MESSAGE: &str =
    "Search is temporarily unavailable for this media type. Please try again later.";

/// v1's authoritative copy for anime and manga search.
pub const DEPRECATED_MEDIA_MESSAGE: &str =
    "Anime and manga categories are deprecated while we revisit provider data quality.";

/// Categories the search contract accepts. Anime and manga stay in the enum and
/// are rejected before any provider call.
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

    /// Tabs v1 renders. Anime and manga are reachable only by an explicit type.
    pub fn tabs() -> &'static [Self] {
        &[Self::Movie, Self::Tv, Self::Game, Self::Book, Self::Comic]
    }
}

/// Provider identity stored on a search hit and echoed by MCP.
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

/// One search hit in the shape MCP and the detail sheet share.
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
}

/// The four search statuses. Messages are the constants above, not free text.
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

/// Trimmed query. An empty result is `empty_query` and does not call a provider.
pub fn normalize_query(query: &str) -> String {
    query.trim().to_owned()
}

/// v1's `Math.max(1, Math.trunc(page))` for a finite integer page.
pub fn normalize_page(page: i64) -> u32 {
    if page < 1 {
        1
    } else {
        u32::try_from(page).unwrap_or(u32::MAX)
    }
}

/// Search one media category. Empty queries and deprecated types never call TMDB.
/// A missing key, transport failure, or malformed body is `provider_unavailable`.
pub async fn search_media(
    catalog: &dyn TmdbCatalog,
    query: &str,
    media_type: SearchableMediaType,
    page: i64,
) -> MediaSearchOutcome {
    let page = normalize_page(page);
    let query = normalize_query(query);
    if let Some(outcome) = local_rejection(&query, media_type, page) {
        return outcome;
    }
    let Some(kind) = tmdb_kind(media_type) else {
        return MediaSearchOutcome::ProviderUnavailable { page };
    };
    match catalog.search(kind, &query, page).await {
        Ok(found) => MediaSearchOutcome::Results {
            results: found.hits.into_iter().map(unified_hit).collect(),
            page,
            total_pages: found.total_pages,
            total_results: found.total_results,
        },
        Err(TmdbFailure::NotConfigured | TmdbFailure::Unavailable) => {
            MediaSearchOutcome::ProviderUnavailable { page }
        }
    }
}

fn tmdb_kind(media_type: SearchableMediaType) -> Option<TmdbKind> {
    match media_type {
        SearchableMediaType::Movie => Some(TmdbKind::Movie),
        SearchableMediaType::Tv => Some(TmdbKind::Tv),
        SearchableMediaType::Game
        | SearchableMediaType::Book
        | SearchableMediaType::Comic
        | SearchableMediaType::Anime
        | SearchableMediaType::Manga => None,
    }
}

fn unified_hit(hit: TmdbSearchHit) -> UnifiedMedia {
    UnifiedMedia {
        provider: MediaProvider::Tmdb,
        id: hit.id,
        media_type: match hit.media_type {
            TmdbKind::Movie => SearchableMediaType::Movie,
            TmdbKind::Tv => SearchableMediaType::Tv,
        },
        title: hit.title,
        release_date: hit.release_date,
        year: hit.year,
        overview: hit.overview,
        poster: hit.poster,
        backdrop: hit.backdrop,
        rating: hit.rating,
    }
}

/// Local rejections that happen before a provider call. `None` means search.
pub fn local_rejection(
    query: &str,
    media_type: SearchableMediaType,
    page: u32,
) -> Option<MediaSearchOutcome> {
    if query.is_empty() {
        return Some(MediaSearchOutcome::EmptyQuery { page });
    }
    if media_type.is_deprecated() {
        return Some(MediaSearchOutcome::DeprecatedMediaType { page });
    }
    None
}
