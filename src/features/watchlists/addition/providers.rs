use super::super::{MediaType, Watchlists};
use super::persist::{self, PersistResult};
use super::{
    CustomItemAddition, CustomItemKind, InsertionIntent, Unchanged, WatchlistWriteResult,
    WriteFailure, check_destination, from_destination, internal_error,
};
use crate::database::entities::watchlist_items;
use crate::integrations::{
    google_books::{GoogleBooksCatalog, GoogleBooksFailure},
    rawg::{RawgCatalog, RawgFailure},
    tmdb::{TmdbCatalog, TmdbFailure},
};
use sea_orm::Set;
use std::{fmt::Write as _, future::Future};

pub(super) const ALREADY_IN_WATCHLIST: &str = "Already in watchlist";
pub const UNSUPPORTED_TV_SOURCE_MESSAGE: &str =
    "TV shows must come from TMDB so Janus can expand them into episodes.";

pub fn new_custom_id() -> String {
    format!("custom-{}", uuid::Uuid::new_v4())
}
pub fn custom_parent_id(parent_title: &str) -> String {
    let mut encoded = String::with_capacity(parent_title.len() + 7);
    encoded.push_str("custom:");
    for byte in parent_title.to_lowercase().bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

pub(super) fn provider_error(
    not_configured: bool,
    label: &str,
    subject: &str,
) -> WatchlistWriteResult {
    if not_configured {
        WatchlistWriteResult::failed(
            WriteFailure::ProviderNotConfigured,
            format!(
                "{subject} additions are unavailable because the {label}integration is not configured."
            ),
        )
    } else {
        WatchlistWriteResult::failed(
            WriteFailure::ProviderUnavailable,
            format!("{subject} is temporarily unavailable. Please try again later."),
        )
    }
}

pub(super) fn tmdb_error(failure: TmdbFailure) -> WatchlistWriteResult {
    provider_error(matches!(failure, TmdbFailure::NotConfigured), "", "TMDB")
}

pub(super) async fn persist_and_map(
    lists: &Watchlists,
    watchlist_id: i64,
    items: &[watchlist_items::ActiveModel],
    insertion: Option<InsertionIntent>,
    added_message: impl FnOnce(u64) -> String,
    unchanged: Unchanged,
) -> WatchlistWriteResult {
    match persist::persist_items(lists, watchlist_id, items, insertion).await {
        Ok(PersistResult::Inserted(count)) => {
            WatchlistWriteResult::from_count(count, added_message(count), unchanged)
        }
        Ok(PersistResult::Destination(failure)) => from_destination(failure),
        Ok(PersistResult::InvalidReference { reference_item_id }) => WatchlistWriteResult::failed(
            WriteFailure::InvalidReference,
            persist::invalid_reference_message(reference_item_id),
        ),
        Err(error) => internal_error(error),
    }
}

pub(super) async fn add_single<
    F: Future<Output = Result<watchlist_items::ActiveModel, WatchlistWriteResult>>,
>(
    lists: &Watchlists,
    watchlist_id: i64,
    provider_id: &str,
    media_type: MediaType,
    insertion: Option<InsertionIntent>,
    added_message: &'static str,
    fetch: F,
) -> WatchlistWriteResult {
    match persist::media_exists(lists, watchlist_id, provider_id, media_type).await {
        Ok(true) => {
            return WatchlistWriteResult::Duplicate {
                message: ALREADY_IN_WATCHLIST.into(),
            };
        }
        Ok(false) => {}
        Err(error) => return internal_error(error),
    }
    match fetch.await {
        Ok(item) => {
            persist_and_map(
                lists,
                watchlist_id,
                &[item],
                insertion,
                |_| added_message.into(),
                Unchanged::Duplicate(ALREADY_IN_WATCHLIST.into()),
            )
            .await
        }
        Err(failure) => failure,
    }
}

pub(super) fn base_item(
    tmdb_id: String,
    source: &str,
    media_type: MediaType,
    title: String,
    poster_path: Option<String>,
    release_date: Option<String>,
) -> watchlist_items::ActiveModel {
    watchlist_items::ActiveModel {
        tmdb_id: Set(tmdb_id),
        source: Set(source.to_owned()),
        media_type: Set(media_type),
        title: Set(title),
        parent_id: Set(None),
        parent_title: Set(None),
        season: Set(None),
        episode: Set(None),
        poster_path: Set(poster_path),
        release_date: Set(release_date),
        vote_average: Set(None),
        runtime: Set(Some(0)),
        authors: Set(None),
        ..Default::default()
    }
}

pub(super) async fn add_movie(
    lists: &Watchlists,
    catalog: &dyn TmdbCatalog,
    watchlist_id: i64,
    tmdb_id: u64,
    insertion: Option<InsertionIntent>,
) -> WatchlistWriteResult {
    let stored_id = tmdb_id.to_string();
    add_single(
        lists,
        watchlist_id,
        &stored_id,
        MediaType::Movie,
        insertion,
        "Added to watchlist",
        async {
            let details = catalog.movie(tmdb_id).await.map_err(tmdb_error)?;
            let mut item = base_item(
                stored_id.clone(),
                "tmdb",
                MediaType::Movie,
                details.title,
                details.poster_path,
                details.release_date,
            );
            item.vote_average = Set(details.vote_average);
            item.runtime = Set(Some(details.runtime));
            Ok(item)
        },
    )
    .await
}

pub(super) async fn add_game(
    lists: &Watchlists,
    catalog: &dyn RawgCatalog,
    watchlist_id: i64,
    rawg_id: &str,
    insertion: Option<InsertionIntent>,
) -> WatchlistWriteResult {
    add_single(
        lists,
        watchlist_id,
        rawg_id,
        MediaType::Game,
        insertion,
        "Added to watchlist",
        async {
            let details = catalog
                .game(rawg_id)
                .await
                .map_err(|f| provider_error(matches!(f, RawgFailure::NotConfigured), "", "RAWG"))?;
            let mut item = base_item(
                rawg_id.to_owned(),
                "rawg",
                MediaType::Game,
                details.title,
                details.poster,
                details.release_date,
            );
            item.vote_average = Set(details.rating);
            Ok(item)
        },
    )
    .await
}

pub(super) async fn add_book(
    lists: &Watchlists,
    catalog: &dyn GoogleBooksCatalog,
    watchlist_id: i64,
    google_books_id: &str,
    insertion: Option<InsertionIntent>,
) -> WatchlistWriteResult {
    add_single(
        lists,
        watchlist_id,
        google_books_id,
        MediaType::Book,
        insertion,
        "Added to watchlist",
        async {
            let details = catalog.book(google_books_id).await.map_err(|f| {
                provider_error(
                    matches!(f, GoogleBooksFailure::NotConfigured),
                    "",
                    "Google Books",
                )
            })?;
            let mut item = base_item(
                google_books_id.to_owned(),
                "google_books",
                MediaType::Book,
                details.title,
                details.poster,
                details.release_date,
            );
            item.vote_average = Set(details.rating);
            item.authors = Set(details.authors.map(Into::into));
            Ok(item)
        },
    )
    .await
}

pub async fn add_custom_item(
    lists: &Watchlists,
    addition: &CustomItemAddition,
) -> WatchlistWriteResult {
    if let Err(failure) = check_destination(lists, addition.watchlist_id, addition.insertion).await
    {
        return failure;
    }
    let (media_type, parent_id, parent_title, episode) = match &addition.kind {
        CustomItemKind::Movie => (MediaType::Movie, None, None, None),
        CustomItemKind::Book => (MediaType::Book, None, None, None),
        CustomItemKind::Game => (MediaType::Game, None, None, None),
        CustomItemKind::Comic => (MediaType::Comic, None, None, None),
        CustomItemKind::UnsupportedTelevision => {
            return WatchlistWriteResult::failed(
                WriteFailure::Unsupported,
                UNSUPPORTED_TV_SOURCE_MESSAGE,
            );
        }
        CustomItemKind::Episode {
            parent_title,
            episode,
        } => (
            MediaType::Episode,
            Some(custom_parent_id(parent_title)),
            Some(parent_title.clone()),
            Some(episode.clone()),
        ),
    };
    let tmdb_id = addition
        .draft_id
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(new_custom_id);
    let mut item = base_item(
        tmdb_id,
        "custom",
        media_type,
        addition.title.as_str().to_owned(),
        None,
        addition
            .release_date
            .as_ref()
            .map(|d| d.as_str().to_owned()),
    );
    item.parent_id = Set(parent_id);
    item.parent_title = Set(parent_title);
    item.episode = Set(episode);
    persist_and_map(
        lists,
        addition.watchlist_id,
        &[item],
        addition.insertion,
        |_| "Added to watchlist".into(),
        Unchanged::Duplicate(ALREADY_IN_WATCHLIST.into()),
    )
    .await
}

pub(super) fn nonempty(value: Option<&str>) -> Option<&str> {
    value.filter(|text| !text.is_empty())
}
