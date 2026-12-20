//! Standalone provider media fetch and shared persistence mapping.

use crate::database::entities::watchlist_items;
use crate::integrations::{
    google_books::{GoogleBooksCatalog, GoogleBooksFailure},
    rawg::{RawgCatalog, RawgFailure},
    tmdb::{TmdbCatalog, TmdbFailure},
};
use sea_orm::Set;
use std::future::Future;

use super::super::{MediaType, Watchlists};
use super::persist::{self, PersistResult};
use super::{
    InsertionIntent, Unchanged, WatchlistWriteResult, WriteFailure, from_destination,
    internal_error,
};

pub(super) const ALREADY_IN_WATCHLIST: &str = "Already in watchlist";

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

pub(super) async fn add_single<F>(
    lists: &Watchlists,
    watchlist_id: i64,
    provider_id: &str,
    media_type: MediaType,
    insertion: Option<InsertionIntent>,
    added_message: &'static str,
    fetch: F,
) -> WatchlistWriteResult
where
    F: Future<Output = Result<watchlist_items::ActiveModel, WatchlistWriteResult>>,
{
    match persist::media_exists(lists, watchlist_id, provider_id, media_type).await {
        Ok(true) => {
            return WatchlistWriteResult::Duplicate {
                message: ALREADY_IN_WATCHLIST.into(),
            };
        }
        Ok(false) => {}
        Err(error) => return internal_error(error),
    }
    let item = match fetch.await {
        Ok(item) => item,
        Err(failure) => return failure,
    };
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
            let details = catalog.game(rawg_id).await.map_err(|failure| {
                provider_error(matches!(failure, RawgFailure::NotConfigured), "", "RAWG")
            })?;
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
            let details = catalog.book(google_books_id).await.map_err(|failure| {
                provider_error(
                    matches!(failure, GoogleBooksFailure::NotConfigured),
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

pub(super) fn nonempty(value: Option<&str>) -> Option<&str> {
    value.filter(|text| !text.is_empty())
}
