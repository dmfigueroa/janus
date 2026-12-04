//! Watchlist addition. Destination checks and provider HTTP finish before the
//! SQLite write transaction opens.

mod book;
mod custom;
mod destination;
mod game;
mod movie;
pub mod order;
mod persist;
mod request;
mod television;

use crate::features::search::DEPRECATED_MEDIA_MESSAGE;
use crate::integrations::Providers;
use crate::integrations::google_books::GoogleBooksFailure;
use crate::integrations::rawg::RawgFailure;
use crate::integrations::tmdb::TmdbFailure;
use sea_orm::DbErr;

use super::Watchlists;

pub use custom::{
    CustomItemAddition, CustomItemKind, CustomMediaType, UNSUPPORTED_TV_SOURCE_MESSAGE,
    add_custom_item, custom_parent_id, new_custom_id,
};
pub use destination::{DestinationFailure, InsertionPosition, validate_addition_destination};
pub use request::{InsertionIntent, MediaAddition};

/// Success codes that still report `success: true` when nothing new was stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteSuccess {
    Added,
    Duplicate,
    NoNewItems,
}

impl WriteSuccess {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Duplicate => "duplicate",
            Self::NoNewItems => "no_new_items",
        }
    }
}

/// Failure codes from v1 `AdditionOutcome.ts`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteFailure {
    NotFound,
    InsertionChoiceRequired,
    NotCustomMode,
    InvalidReference,
    ValidationError,
    Unsupported,
    ProviderUnavailable,
    ProviderNotConfigured,
    InternalError,
}

impl WriteFailure {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::InsertionChoiceRequired => "insertion_choice_required",
            Self::NotCustomMode => "not_custom_mode",
            Self::InvalidReference => "invalid_reference",
            Self::ValidationError => "validation_error",
            Self::Unsupported => "unsupported",
            Self::ProviderUnavailable => "provider_unavailable",
            Self::ProviderNotConfigured => "provider_not_configured",
            Self::InternalError => "internal_error",
        }
    }
}

/// Authoritative addition result. `affected_count` is 0 unless items were inserted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchlistWriteResult {
    Added {
        message: String,
        affected_count: u32,
    },
    Duplicate {
        message: String,
    },
    NoNewItems {
        message: String,
    },
    Failed {
        code: WriteFailure,
        message: String,
    },
}

impl WatchlistWriteResult {
    pub fn success(&self) -> bool {
        !matches!(self, Self::Failed { .. })
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Added { .. } => "added",
            Self::Duplicate { .. } => "duplicate",
            Self::NoNewItems { .. } => "no_new_items",
            Self::Failed { code, .. } => code.as_str(),
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Added { message, .. }
            | Self::Duplicate { message }
            | Self::NoNewItems { message }
            | Self::Failed { message, .. } => message,
        }
    }

    pub fn affected_count(&self) -> u32 {
        match self {
            Self::Added { affected_count, .. } => *affected_count,
            _ => 0,
        }
    }

    pub fn failed(code: WriteFailure, message: impl Into<String>) -> Self {
        Self::Failed {
            code,
            message: message.into(),
        }
    }

    /// v1 `addedItemsResult`. A zero count uses `unchanged` instead of `added`.
    pub fn from_count(
        affected_count: u32,
        added_message: impl Into<String>,
        unchanged: Unchanged,
    ) -> Self {
        if affected_count > 0 {
            Self::Added {
                message: added_message.into(),
                affected_count,
            }
        } else {
            match unchanged {
                Unchanged::Duplicate(message) => Self::Duplicate { message },
                Unchanged::NoNewItems(message) => Self::NoNewItems { message },
            }
        }
    }
}

/// Which success code a zero insert uses.
pub enum Unchanged {
    Duplicate(String),
    NoNewItems(String),
}

/// Adds one parsed provider item.
///
/// The watchlist mode is checked before any provider call. Provider metadata is
/// fetched only after that check and the duplicate read, and the write
/// transaction opens after the fetch returns.
pub async fn add_provider_media(
    lists: &Watchlists,
    providers: &Providers,
    addition: &MediaAddition,
) -> WatchlistWriteResult {
    let mode = match persist::order_mode(lists, addition.watchlist_id()).await {
        Ok(mode) => mode,
        Err(error) => return internal_error(error),
    };
    if let Err(failure) = validate_addition_destination(mode, addition.insertion().position) {
        return from_destination(failure);
    }
    match addition {
        MediaAddition::Movie {
            watchlist_id,
            tmdb_id,
            insertion,
        } => {
            movie::add_movie(
                lists,
                providers.tmdb.as_ref(),
                *watchlist_id,
                *tmdb_id,
                insertion,
            )
            .await
        }
        MediaAddition::Television {
            watchlist_id,
            show_id,
            title,
            insertion,
        } => {
            television::add_show(
                lists,
                providers.tmdb.as_ref(),
                *watchlist_id,
                *show_id,
                title,
                insertion,
            )
            .await
        }
        MediaAddition::Episode {
            watchlist_id,
            episode_id,
            show_id,
            show_title,
            insertion,
        } => {
            television::add_episode(
                lists,
                providers.tmdb.as_ref(),
                *watchlist_id,
                *episode_id,
                *show_id,
                show_title.as_deref(),
                insertion,
            )
            .await
        }
        MediaAddition::Game {
            watchlist_id,
            rawg_id,
            insertion,
        } => {
            game::add_game(
                lists,
                providers.rawg.as_ref(),
                *watchlist_id,
                rawg_id,
                insertion,
            )
            .await
        }
        MediaAddition::Book {
            watchlist_id,
            google_books_id,
            insertion,
        } => {
            book::add_book(
                lists,
                providers.google_books.as_ref(),
                *watchlist_id,
                google_books_id,
                insertion,
            )
            .await
        }
        MediaAddition::Comic { .. } => stub_comic(providers.comicvine_configured),
        MediaAddition::Deprecated { .. } => WatchlistWriteResult::failed(
            WriteFailure::Unsupported,
            format!(
                "{DEPRECATED_MEDIA_MESSAGE} New anime and manga items cannot be added to watchlists."
            ),
        ),
    }
}

fn stub_comic(configured: bool) -> WatchlistWriteResult {
    if !configured {
        return WatchlistWriteResult::failed(
            WriteFailure::ProviderNotConfigured,
            "Comic additions are unavailable because the ComicVine integration is not configured.",
        );
    }
    WatchlistWriteResult::failed(
        WriteFailure::ProviderUnavailable,
        "ComicVine is temporarily unavailable. Please try again later.",
    )
}

fn from_destination(failure: DestinationFailure) -> WatchlistWriteResult {
    let code = match failure {
        DestinationFailure::NotFound => WriteFailure::NotFound,
        DestinationFailure::InsertionChoiceRequired => WriteFailure::InsertionChoiceRequired,
        DestinationFailure::NotCustomMode => WriteFailure::NotCustomMode,
    };
    WatchlistWriteResult::failed(code, failure.message())
}

fn tmdb_failure(failure: TmdbFailure) -> WatchlistWriteResult {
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

fn rawg_failure(failure: RawgFailure) -> WatchlistWriteResult {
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

fn google_books_failure(failure: GoogleBooksFailure) -> WatchlistWriteResult {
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

fn internal_error(_error: DbErr) -> WatchlistWriteResult {
    WatchlistWriteResult::failed(
        WriteFailure::InternalError,
        "The addition failed unexpectedly.",
    )
}
