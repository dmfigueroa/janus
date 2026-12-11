//! Google Books addition. The duplicate read and the volume fetch both finish
//! before [`super::persist::persist_items`] opens its write transaction.

use crate::integrations::google_books::{Book, GoogleBooksCatalog};

use super::super::MediaType;
use super::persist::{self, NewItem, PersistResult};
use super::request::InsertionIntent;
use super::{
    Unchanged, WatchlistWriteResult, Watchlists, WriteFailure, google_books_failure, internal_error,
};

pub(super) async fn add_book(
    lists: &Watchlists,
    catalog: &dyn GoogleBooksCatalog,
    watchlist_id: i64,
    google_books_id: &str,
    insertion: &InsertionIntent,
) -> WatchlistWriteResult {
    let exists =
        match persist::media_exists(lists, watchlist_id, google_books_id, MediaType::Book).await {
            Ok(exists) => exists,
            Err(error) => return internal_error(error),
        };
    if exists {
        return WatchlistWriteResult::Duplicate {
            message: "Already in watchlist".into(),
        };
    }
    let details = match catalog.book(google_books_id).await {
        Ok(details) => details,
        Err(failure) => return google_books_failure(failure),
    };
    match persist::persist_items(
        lists,
        watchlist_id,
        &[book_item(google_books_id.to_owned(), details)],
        insertion,
    )
    .await
    {
        Ok(PersistResult::Inserted(count)) => WatchlistWriteResult::from_count(
            count,
            "Added to watchlist",
            Unchanged::Duplicate("Already in watchlist".into()),
        ),
        Ok(PersistResult::Destination(failure)) => super::from_destination(failure),
        Ok(PersistResult::InvalidReference { reference_item_id }) => WatchlistWriteResult::failed(
            WriteFailure::InvalidReference,
            persist::invalid_reference_message(reference_item_id),
        ),
        Err(error) => internal_error(error),
    }
}

fn book_item(google_books_id: String, details: Book) -> NewItem {
    NewItem {
        tmdb_id: google_books_id,
        source: "google_books",
        media_type: MediaType::Book,
        title: details.title,
        parent_id: None,
        parent_title: None,
        season: None,
        episode: None,
        poster_path: details.poster,
        release_date: details.release_date,
        vote_average: details.rating,
        runtime: 0,
        authors: details.authors.map(Into::into),
    }
}
