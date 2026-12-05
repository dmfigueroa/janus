//! Provider dispatch for one search request.
//!
//! Each provider failure collapses to `provider_unavailable`; this layer never
//! exposes provider-specific error codes to callers.

use crate::integrations::Providers;
use crate::integrations::comicvine::ComicvineCatalog;
use crate::integrations::google_books::GoogleBooksCatalog;
use crate::integrations::rawg::RawgCatalog;
use crate::integrations::tmdb::{TmdbCatalog, TmdbKind};

use super::{
    MediaProvider, MediaSearchOutcome, SearchableMediaType, UnifiedMedia, local_rejection,
    normalize_page, normalize_query,
};

const PAGE_SIZE: u32 = 20;

/// Search one media category through the matching provider.
///
/// Empty queries and deprecated types never call a provider. A missing key,
/// transport failure, or malformed body is `provider_unavailable`.
pub async fn search_media(
    providers: &Providers,
    query: &str,
    media_type: SearchableMediaType,
    page: i64,
) -> MediaSearchOutcome {
    let page = normalize_page(page);
    let query = normalize_query(query);
    if let Some(outcome) = local_rejection(&query, media_type, page) {
        return outcome;
    }
    match media_type {
        SearchableMediaType::Movie => {
            search_tmdb(providers.tmdb.as_ref(), TmdbKind::Movie, &query, page).await
        }
        SearchableMediaType::Tv => {
            search_tmdb(providers.tmdb.as_ref(), TmdbKind::Tv, &query, page).await
        }
        SearchableMediaType::Game => search_rawg(providers.rawg.as_ref(), &query, page).await,
        SearchableMediaType::Book => {
            search_books(providers.google_books.as_ref(), &query, page).await
        }
        SearchableMediaType::Comic => {
            search_comics(providers.comicvine.as_ref(), &query, page).await
        }
        SearchableMediaType::Anime | SearchableMediaType::Manga => {
            MediaSearchOutcome::ProviderUnavailable { page }
        }
    }
}

async fn search_tmdb(
    catalog: &dyn TmdbCatalog,
    kind: TmdbKind,
    query: &str,
    page: u32,
) -> MediaSearchOutcome {
    match catalog.search(kind, query, page).await {
        Ok(found) => MediaSearchOutcome::Results {
            results: found
                .hits
                .into_iter()
                .map(|hit| UnifiedMedia {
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
                    authors: None,
                })
                .collect(),
            page,
            total_pages: found.total_pages,
            total_results: found.total_results,
        },
        Err(_) => MediaSearchOutcome::ProviderUnavailable { page },
    }
}

async fn search_rawg(catalog: &dyn RawgCatalog, query: &str, page: u32) -> MediaSearchOutcome {
    match catalog.search(query, page).await {
        Ok(found) => MediaSearchOutcome::Results {
            results: found
                .hits
                .into_iter()
                .map(|hit| UnifiedMedia {
                    provider: MediaProvider::Rawg,
                    id: hit.id,
                    media_type: SearchableMediaType::Game,
                    title: hit.title,
                    release_date: hit.release_date,
                    year: hit.year,
                    overview: hit.overview,
                    poster: hit.poster,
                    backdrop: None,
                    rating: hit.rating,
                    authors: None,
                })
                .collect(),
            page,
            total_pages: total_pages(found.total_results),
            total_results: found.total_results,
        },
        Err(_) => MediaSearchOutcome::ProviderUnavailable { page },
    }
}

async fn search_books(
    catalog: &dyn GoogleBooksCatalog,
    query: &str,
    page: u32,
) -> MediaSearchOutcome {
    match catalog.search(query, page).await {
        Ok(found) => MediaSearchOutcome::Results {
            results: found
                .hits
                .into_iter()
                .map(|hit| UnifiedMedia {
                    provider: MediaProvider::GoogleBooks,
                    id: hit.id,
                    media_type: SearchableMediaType::Book,
                    title: hit.title,
                    release_date: hit.release_date,
                    year: hit.year,
                    overview: hit.overview,
                    poster: hit.poster,
                    backdrop: None,
                    rating: hit.rating,
                    authors: hit.authors,
                })
                .collect(),
            page,
            total_pages: total_pages(found.total_results),
            total_results: found.total_results,
        },
        Err(_) => MediaSearchOutcome::ProviderUnavailable { page },
    }
}

async fn search_comics(
    catalog: &dyn ComicvineCatalog,
    query: &str,
    page: u32,
) -> MediaSearchOutcome {
    match catalog.search(query, page).await {
        Ok(found) => MediaSearchOutcome::Results {
            results: found
                .hits
                .into_iter()
                .map(|hit| UnifiedMedia {
                    provider: MediaProvider::Comicvine,
                    id: hit.id,
                    media_type: SearchableMediaType::Comic,
                    title: hit.title,
                    release_date: None,
                    year: hit.year,
                    overview: hit.overview,
                    poster: hit.poster,
                    backdrop: None,
                    rating: None,
                    authors: None,
                })
                .collect(),
            page,
            total_pages: total_pages(found.total_results),
            total_results: found.total_results,
        },
        Err(_) => MediaSearchOutcome::ProviderUnavailable { page },
    }
}

fn total_pages(total_results: u32) -> u32 {
    total_results.div_ceil(PAGE_SIZE).max(1)
}
