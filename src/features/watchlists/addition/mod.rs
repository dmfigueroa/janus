//! Watchlist addition. Destination checks and provider HTTP finish before the
//! SQLite write transaction opens.

mod custom;
pub mod order;
mod persist;
mod providers;
mod series;
mod types;

use crate::features::search::DEPRECATED_MEDIA_MESSAGE;
use crate::integrations::Providers;
use sea_orm::DbErr;

use super::Watchlists;

pub use custom::{
    CustomItemAddition, CustomItemKind, CustomMediaType, UNSUPPORTED_TV_SOURCE_MESSAGE,
    add_custom_item, custom_parent_id, new_custom_id,
};
pub use types::{
    ComicParent, DestinationFailure, INSERTION_CHOICE_MESSAGE, InsertionIntent, InsertionPosition,
    MediaAddition, NOT_CUSTOM_MODE_MESSAGE, WATCHLIST_NOT_FOUND_MESSAGE,
    validate_addition_destination,
};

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchlistWriteResult {
    Added {
        message: String,
        affected_count: u64,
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

pub enum Unchanged {
    Duplicate(String),
    NoNewItems(String),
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

    pub fn affected_count(&self) -> u64 {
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

    pub fn from_count(
        affected_count: u64,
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

pub async fn add_provider_media(
    lists: &Watchlists,
    providers: &Providers,
    addition: &MediaAddition,
) -> WatchlistWriteResult {
    let mode = match persist::order_mode(lists, addition.watchlist_id()).await {
        Ok(mode) => mode,
        Err(error) => return internal_error(error),
    };
    if let Err(failure) =
        validate_addition_destination(mode, addition.insertion().map(InsertionIntent::position))
    {
        return from_destination(failure);
    }
    match addition {
        MediaAddition::Movie {
            watchlist_id,
            tmdb_id,
            insertion,
        } => {
            providers::add_movie(
                lists,
                providers.tmdb.as_ref(),
                *watchlist_id,
                *tmdb_id,
                *insertion,
            )
            .await
        }
        MediaAddition::Television {
            watchlist_id,
            show_id,
            title,
            insertion,
        } => {
            series::add_show(
                lists,
                providers.tmdb.as_ref(),
                *watchlist_id,
                *show_id,
                title,
                *insertion,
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
            series::add_episode(
                lists,
                providers.tmdb.as_ref(),
                *watchlist_id,
                *episode_id,
                *show_id,
                show_title.as_deref(),
                *insertion,
            )
            .await
        }
        MediaAddition::Game {
            watchlist_id,
            rawg_id,
            insertion,
        } => {
            providers::add_game(
                lists,
                providers.rawg.as_ref(),
                *watchlist_id,
                rawg_id,
                *insertion,
            )
            .await
        }
        MediaAddition::Book {
            watchlist_id,
            google_books_id,
            insertion,
        } => {
            providers::add_book(
                lists,
                providers.google_books.as_ref(),
                *watchlist_id,
                google_books_id,
                *insertion,
            )
            .await
        }
        MediaAddition::ComicVolume {
            watchlist_id,
            volume_id,
            title,
            insertion,
        } => {
            series::add_volume(
                lists,
                providers.comicvine.as_ref(),
                *watchlist_id,
                volume_id,
                title,
                *insertion,
            )
            .await
        }
        MediaAddition::ComicIssue {
            watchlist_id,
            issue_id,
            parent,
            insertion,
        } => {
            series::add_issue(
                lists,
                providers.comicvine.as_ref(),
                *watchlist_id,
                issue_id,
                parent.as_ref(),
                *insertion,
            )
            .await
        }
        MediaAddition::Deprecated { .. } => WatchlistWriteResult::failed(
            WriteFailure::Unsupported,
            format!(
                "{DEPRECATED_MEDIA_MESSAGE} New anime and manga items cannot be added to watchlists."
            ),
        ),
    }
}

pub(super) fn from_destination(failure: DestinationFailure) -> WatchlistWriteResult {
    let code = match failure {
        DestinationFailure::NotFound => WriteFailure::NotFound,
        DestinationFailure::InsertionChoiceRequired => WriteFailure::InsertionChoiceRequired,
        DestinationFailure::NotCustomMode => WriteFailure::NotCustomMode,
    };
    WatchlistWriteResult::failed(code, failure.message())
}

pub(super) fn internal_error(_error: DbErr) -> WatchlistWriteResult {
    WatchlistWriteResult::failed(
        WriteFailure::InternalError,
        "The addition failed unexpectedly.",
    )
}
