pub mod web;

use crate::features::watchlists::{ItemOrderMode, WatchlistRecord};
use crate::http::str_enum;
use crate::integrations::{Providers, tmdb::TmdbKind};
use std::borrow::Cow;

pub const EMPTY_QUERY_MESSAGE: &str = "Enter a search term to find media.";
pub const PROVIDER_UNAVAILABLE_MESSAGE: &str =
    "Search is temporarily unavailable for this media type. Please try again later.";
pub const DEPRECATED_MEDIA_MESSAGE: &str =
    "Anime and manga categories are deprecated while we revisit provider data quality.";
const PAGE_SIZE: u32 = 20;

str_enum!(pub enum SearchableMediaType {
    Movie => "movie", Tv => "tv", Game => "game", Book => "book", Comic => "comic", Anime => "anime", Manga => "manga",
});

impl SearchableMediaType {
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

str_enum!(pub enum MediaProvider {
    Tmdb => "tmdb", Rawg => "rawg", GoogleBooks => "google_books", Comicvine => "comicvine", Anilist => "anilist",
});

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

impl UnifiedMedia {
    fn base(provider: MediaProvider, id: String, media_type: SearchableMediaType, title: String) -> Self {
        Self {
            provider,
            id,
            media_type,
            title,
            release_date: None,
            year: None,
            overview: None,
            poster: None,
            backdrop: None,
            rating: None,
            authors: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum MediaSearchOutcome {
    Results { results: Vec<UnifiedMedia>, page: u32, total_pages: u32, total_results: u32 },
    EmptyQuery { page: u32 },
    DeprecatedMediaType { page: u32 },
    ProviderUnavailable { page: u32 },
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
    if page < 1 { 1 } else { u32::try_from(page).unwrap_or(u32::MAX) }
}

pub fn local_rejection(query: &str, media_type: SearchableMediaType, page: u32) -> Option<MediaSearchOutcome> {
    if query.is_empty() {
        Some(MediaSearchOutcome::EmptyQuery { page })
    } else if media_type.is_deprecated() {
        Some(MediaSearchOutcome::DeprecatedMediaType { page })
    } else {
        None
    }
}

pub async fn search_media(
    providers: &Providers,

    query: &str,

    media_type: SearchableMediaType,

    page: i64,
) -> MediaSearchOutcome {
    let (page, query) = (normalize_page(page), query.trim());
    if let Some(outcome) = local_rejection(query, media_type, page) {
        return outcome;
    }
    let pages = |total: u32| total.div_ceil(PAGE_SIZE).max(1);
    let ok =
        |results, total_pages, total_results| MediaSearchOutcome::Results { results, page, total_pages, total_results };
    let unavail = MediaSearchOutcome::ProviderUnavailable { page };
    macro_rules! map_hits {
        ($hits:expr, $prov:expr, $mt:expr, $item:ident => { $($field:ident : $val:expr),* $(,)? }) => {
            $hits.into_iter().map(|$item| UnifiedMedia { $($field: $val,)* ..UnifiedMedia::base($prov, $item.id, $mt, $item.title) }).collect()
        };
    }
    match media_type {
        SearchableMediaType::Movie | SearchableMediaType::Tv => {
            let kind = if media_type == SearchableMediaType::Movie { TmdbKind::Movie } else { TmdbKind::Tv };
            let Ok(r) = providers.tmdb.search(kind, query, page).await else { return unavail };
            ok(
                map_hits!(r.hits, MediaProvider::Tmdb, if h.media_type == TmdbKind::Movie { SearchableMediaType::Movie } else { SearchableMediaType::Tv }, h => {
                    release_date: h.release_date, year: h.year, overview: h.overview, poster: h.poster, backdrop: h.backdrop, rating: h.rating,
                }),
                r.total_pages,
                r.total_results,
            )
        }
        SearchableMediaType::Game => {
            let Ok(r) = providers.rawg.search(query, page).await else { return unavail };
            ok(
                map_hits!(r.hits, MediaProvider::Rawg, SearchableMediaType::Game, h => {
                    release_date: h.release_date, year: h.year, overview: h.overview, poster: h.poster, rating: h.rating,
                }),
                pages(r.total_results),
                r.total_results,
            )
        }
        SearchableMediaType::Book => {
            let Ok(r) = providers.google_books.search(query, page).await else { return unavail };
            ok(
                map_hits!(r.hits, MediaProvider::GoogleBooks, SearchableMediaType::Book, h => {
                    release_date: h.release_date, year: h.year, overview: h.overview, poster: h.poster, rating: h.rating, authors: h.authors,
                }),
                pages(r.total_results),
                r.total_results,
            )
        }
        SearchableMediaType::Comic => {
            let Ok(r) = providers.comicvine.search(query, page).await else { return unavail };
            ok(
                map_hits!(r.hits, MediaProvider::Comicvine, SearchableMediaType::Comic, h => {
                    year: h.year, overview: h.overview, poster: h.poster,
                }),
                pages(r.total_results),
                r.total_results,
            )
        }
        SearchableMediaType::Anime | SearchableMediaType::Manga => unavail,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ListChoice {
    pub(crate) id: i64,
    pub(crate) name: String,
    pub(crate) custom: bool,
}

impl ListChoice {
    pub(crate) fn from_record(r: &WatchlistRecord) -> Self {
        Self { id: r.id, name: r.name.clone(), custom: r.item_order_mode == ItemOrderMode::Custom }
    }

    pub(crate) fn is_selected(&self, selected_id: &Option<i64>) -> bool {
        *selected_id == Some(self.id)
    }

    pub(crate) fn is_anticipated(&self, anticipated_id: &Option<i64>) -> bool {
        *anticipated_id == Some(self.id)
    }
}

pub(crate) const MAX_DESTINATION_CHOICES: usize = 100;

pub(crate) async fn load_destination_choices(
    lists: &crate::features::watchlists::Watchlists,
    query: &str,
    preferred_ids: &[i64],
    limit: usize,
) -> Result<Vec<ListChoice>, sea_orm::DbErr> {
    use crate::database::entities::watchlists::{Column, Entity};
    use sea_orm::{EntityTrait, QuerySelect};
    let mut rows: Vec<(i64, String, ItemOrderMode, Option<String>, String)> = Entity::find()
        .select_only()
        .columns([Column::Id, Column::Name, Column::ItemOrderMode, Column::LastItemAddedAt, Column::CreatedAt])
        .into_tuple()
        .all(&lists.0)
        .await?;
    fn normalize_stamp<'a>(last_added: &'a Option<String>, created: &'a str) -> Cow<'a, str> {
        let raw = last_added.as_deref().unwrap_or(created).trim();
        let trimmed = raw.strip_suffix('Z').unwrap_or(raw);
        if trimmed.contains('T') { Cow::Owned(trimmed.replace('T', " ")) } else { Cow::Borrowed(trimmed) }
    }
    rows.sort_by(|left, right| {
        normalize_stamp(&right.3, &right.4).cmp(&normalize_stamp(&left.3, &left.4)).then_with(|| right.0.cmp(&left.0))
    });
    let needle = query.trim().to_lowercase();
    let mut choices = Vec::with_capacity(limit.min(rows.len()));
    let mut deferred_preferred = Vec::new();
    for (id, name, mode, _, _) in rows {
        let matches_query = needle.is_empty() || crate::features::watchlists::contains_case_insensitive(&name, &needle);
        if !matches_query {
            continue;
        }
        let choice = ListChoice { id, name, custom: mode == ItemOrderMode::Custom };
        if choices.len() < limit {
            choices.push(choice);
        } else if preferred_ids.contains(&id) {
            deferred_preferred.push(choice);
        }
    }
    if !deferred_preferred.is_empty() {
        for choice in deferred_preferred {
            if !choices.iter().any(|existing| existing.id == choice.id) {
                if choices.len() >= limit && !choices.is_empty() {
                    choices.pop();
                }
                choices.push(choice);
            }
        }
    }
    Ok(choices)
}
