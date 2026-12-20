//! Watchlist addition. Destination checks and provider HTTP finish before the
//! SQLite write transaction opens.

pub mod order;
mod persist;
mod providers;
mod series;
mod types;

use super::Watchlists;
use crate::features::search::DEPRECATED_MEDIA_MESSAGE;
use crate::integrations::Providers;
use sea_orm::DbErr;

pub use providers::{
    UNSUPPORTED_TV_SOURCE_MESSAGE, add_custom_item, custom_parent_id, new_custom_id,
};
pub use types::{
    ComicParent, CustomItemAddition, CustomItemKind, CustomMediaType, DestinationFailure,
    INSERTION_CHOICE_MESSAGE, InsertionIntent, InsertionPosition, MediaAddition,
    NOT_CUSTOM_MODE_MESSAGE, WATCHLIST_NOT_FOUND_MESSAGE, validate_addition_destination,
};

crate::http::str_enum!(pub enum WriteFailure {
    NotFound => "not_found",
    InsertionChoiceRequired => "insertion_choice_required",
    NotCustomMode => "not_custom_mode",
    InvalidReference => "invalid_reference",
    ValidationError => "validation_error",
    Unsupported => "unsupported",
    ProviderUnavailable => "provider_unavailable",
    ProviderNotConfigured => "provider_not_configured",
    InternalError => "internal_error",
});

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

pub(super) async fn check_destination(
    lists: &Watchlists,
    watchlist_id: i64,
    insertion: Option<InsertionIntent>,
) -> Result<(), WatchlistWriteResult> {
    let mode = persist::order_mode(lists, watchlist_id)
        .await
        .map_err(internal_error)?;
    validate_addition_destination(mode, insertion.map(InsertionIntent::position))
        .map_err(from_destination)
}

pub async fn add_provider_media(
    lists: &Watchlists,
    providers: &Providers,
    addition: &MediaAddition,
) -> WatchlistWriteResult {
    let (id, ins) = addition.destination();
    if let Err(failure) = check_destination(lists, id, ins).await {
        return failure;
    }
    match addition {
        MediaAddition::Movie { tmdb_id, .. } => {
            providers::add_movie(lists, providers.tmdb.as_ref(), id, *tmdb_id, ins).await
        }
        MediaAddition::Television { show_id, title, .. } => {
            series::add_show(lists, providers.tmdb.as_ref(), id, *show_id, title, ins).await
        }
        MediaAddition::Episode {
            episode_id,
            show_id,
            show_title,
            ..
        } => {
            series::add_episode(
                lists,
                providers.tmdb.as_ref(),
                id,
                *episode_id,
                *show_id,
                show_title.as_deref(),
                ins,
            )
            .await
        }
        MediaAddition::Game { rawg_id, .. } => {
            providers::add_game(lists, providers.rawg.as_ref(), id, rawg_id, ins).await
        }
        MediaAddition::Book {
            google_books_id, ..
        } => {
            providers::add_book(
                lists,
                providers.google_books.as_ref(),
                id,
                google_books_id,
                ins,
            )
            .await
        }
        MediaAddition::ComicVolume {
            volume_id, title, ..
        } => {
            series::add_volume(
                lists,
                providers.comicvine.as_ref(),
                id,
                volume_id,
                title,
                ins,
            )
            .await
        }
        MediaAddition::ComicIssue {
            issue_id, parent, ..
        } => {
            series::add_issue(
                lists,
                providers.comicvine.as_ref(),
                id,
                issue_id,
                parent.as_ref(),
                ins,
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
