use super::{
    MediaProvider, MediaSearchOutcome, SearchableMediaType, UnifiedMedia, local_rejection,
    normalize_page,
};
use crate::integrations::Providers;
use crate::integrations::comicvine::ComicvineSearchHit;
use crate::integrations::google_books::Book;
use crate::integrations::rawg::RawgGame;
use crate::integrations::tmdb::{TmdbKind, TmdbSearchHit};

const PAGE_SIZE: u32 = 20;

fn hit(
    provider: MediaProvider,
    id: String,
    media_type: SearchableMediaType,
    title: String,
    year: Option<String>,
    overview: Option<String>,
    poster: Option<String>,
) -> UnifiedMedia {
    UnifiedMedia {
        provider,
        id,
        media_type,
        title,
        release_date: None,
        year,
        overview,
        poster,
        backdrop: None,
        rating: None,
        authors: None,
    }
}

impl From<TmdbSearchHit> for UnifiedMedia {
    fn from(h: TmdbSearchHit) -> Self {
        let kind = match h.media_type {
            TmdbKind::Movie => SearchableMediaType::Movie,
            TmdbKind::Tv => SearchableMediaType::Tv,
        };
        Self {
            release_date: h.release_date,
            backdrop: h.backdrop,
            rating: h.rating,
            ..hit(
                MediaProvider::Tmdb,
                h.id,
                kind,
                h.title,
                h.year,
                h.overview,
                h.poster,
            )
        }
    }
}

impl From<RawgGame> for UnifiedMedia {
    fn from(h: RawgGame) -> Self {
        Self {
            release_date: h.release_date,
            rating: h.rating,
            ..hit(
                MediaProvider::Rawg,
                h.id,
                SearchableMediaType::Game,
                h.title,
                h.year,
                h.overview,
                h.poster,
            )
        }
    }
}

impl From<Book> for UnifiedMedia {
    fn from(h: Book) -> Self {
        Self {
            release_date: h.release_date,
            rating: h.rating,
            authors: h.authors,
            ..hit(
                MediaProvider::GoogleBooks,
                h.id,
                SearchableMediaType::Book,
                h.title,
                h.year,
                h.overview,
                h.poster,
            )
        }
    }
}

impl From<ComicvineSearchHit> for UnifiedMedia {
    fn from(h: ComicvineSearchHit) -> Self {
        hit(
            MediaProvider::Comicvine,
            h.id,
            SearchableMediaType::Comic,
            h.title,
            h.year,
            h.overview,
            h.poster,
        )
    }
}

fn finish<H: Into<UnifiedMedia>, E>(
    page: u32,
    result: Result<(Vec<H>, u32, u32), E>,
) -> MediaSearchOutcome {
    match result {
        Ok((hits, total_pages, total_results)) => MediaSearchOutcome::Results {
            results: hits.into_iter().map(Into::into).collect(),
            page,
            total_pages,
            total_results,
        },
        Err(_) => MediaSearchOutcome::ProviderUnavailable { page },
    }
}

pub async fn search_media(
    providers: &Providers,
    query: &str,
    media_type: SearchableMediaType,
    page: i64,
) -> MediaSearchOutcome {
    let page = normalize_page(page);
    let query = query.trim();
    if let Some(outcome) = local_rejection(query, media_type, page) {
        return outcome;
    }
    let pages = |total: u32| total.div_ceil(PAGE_SIZE).max(1);
    match media_type {
        SearchableMediaType::Movie => finish(
            page,
            providers
                .tmdb
                .search(TmdbKind::Movie, query, page)
                .await
                .map(|r| (r.hits, r.total_pages, r.total_results)),
        ),
        SearchableMediaType::Tv => finish(
            page,
            providers
                .tmdb
                .search(TmdbKind::Tv, query, page)
                .await
                .map(|r| (r.hits, r.total_pages, r.total_results)),
        ),
        SearchableMediaType::Game => finish(
            page,
            providers
                .rawg
                .search(query, page)
                .await
                .map(|r| (r.hits, pages(r.total_results), r.total_results)),
        ),
        SearchableMediaType::Book => finish(
            page,
            providers
                .google_books
                .search(query, page)
                .await
                .map(|r| (r.hits, pages(r.total_results), r.total_results)),
        ),
        SearchableMediaType::Comic => finish(
            page,
            providers
                .comicvine
                .search(query, page)
                .await
                .map(|r| (r.hits, pages(r.total_results), r.total_results)),
        ),
        SearchableMediaType::Anime | SearchableMediaType::Manga => {
            MediaSearchOutcome::ProviderUnavailable { page }
        }
    }
}
