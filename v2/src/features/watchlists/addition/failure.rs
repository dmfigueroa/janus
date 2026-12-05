//! Provider failures mapped to watchlist write results.

use crate::integrations::comicvine::ComicvineFailure;
use crate::integrations::google_books::GoogleBooksFailure;
use crate::integrations::rawg::RawgFailure;
use crate::integrations::tmdb::TmdbFailure;

use super::{WatchlistWriteResult, WriteFailure};

pub(super) fn tmdb_failure(failure: TmdbFailure) -> WatchlistWriteResult {
    match failure {
        TmdbFailure::NotConfigured => WatchlistWriteResult::failed(
            WriteFailure::ProviderNotConfigured,
            "TMDB additions are unavailable because the integration is not configured.",
        ),
        TmdbFailure::Unavailable => WatchlistWriteResult::failed(
            WriteFailure::ProviderUnavailable,
            "TMDB is temporarily unavailable. Please try again later.",
        ),
    }
}

pub(super) fn rawg_failure(failure: RawgFailure) -> WatchlistWriteResult {
    match failure {
        RawgFailure::NotConfigured => WatchlistWriteResult::failed(
            WriteFailure::ProviderNotConfigured,
            "RAWG additions are unavailable because the integration is not configured.",
        ),
        RawgFailure::Unavailable => WatchlistWriteResult::failed(
            WriteFailure::ProviderUnavailable,
            "RAWG is temporarily unavailable. Please try again later.",
        ),
    }
}

pub(super) fn google_books_failure(failure: GoogleBooksFailure) -> WatchlistWriteResult {
    match failure {
        GoogleBooksFailure::NotConfigured => WatchlistWriteResult::failed(
            WriteFailure::ProviderNotConfigured,
            "Google Books additions are unavailable because the integration is not configured.",
        ),
        GoogleBooksFailure::Unavailable => WatchlistWriteResult::failed(
            WriteFailure::ProviderUnavailable,
            "Google Books is temporarily unavailable. Please try again later.",
        ),
    }
}

pub(super) fn comicvine_failure(failure: ComicvineFailure) -> WatchlistWriteResult {
    match failure {
        ComicvineFailure::NotConfigured => WatchlistWriteResult::failed(
            WriteFailure::ProviderNotConfigured,
            "Comic additions are unavailable because the ComicVine integration is not configured.",
        ),
        ComicvineFailure::Unavailable => WatchlistWriteResult::failed(
            WriteFailure::ProviderUnavailable,
            "ComicVine is temporarily unavailable. Please try again later.",
        ),
    }
}
