//! RAWG game addition. The duplicate read and the game fetch both finish
//! before [`super::persist::persist_items`] opens its write transaction.

use crate::integrations::rawg::{RawgCatalog, RawgGame};

use super::super::MediaType;
use super::persist::{self, NewItem, PersistResult};
use super::request::InsertionIntent;
use super::{
    Unchanged, WatchlistWriteResult, Watchlists, WriteFailure, internal_error, rawg_failure,
};

pub(super) async fn add_game(
    lists: &Watchlists,
    catalog: &dyn RawgCatalog,
    watchlist_id: i64,
    rawg_id: &str,
    insertion: &InsertionIntent,
) -> WatchlistWriteResult {
    let exists = match persist::media_exists(lists, watchlist_id, rawg_id, MediaType::Game).await {
        Ok(exists) => exists,
        Err(error) => return internal_error(error),
    };
    if exists {
        return WatchlistWriteResult::Duplicate {
            message: "Already in watchlist".into(),
        };
    }
    let details = match catalog.game(rawg_id).await {
        Ok(details) => details,
        Err(failure) => return rawg_failure(failure),
    };
    match persist::persist_items(
        lists,
        watchlist_id,
        &[game_item(rawg_id.to_owned(), details)],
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

fn game_item(rawg_id: String, details: RawgGame) -> NewItem {
    NewItem {
        tmdb_id: rawg_id,
        source: "rawg",
        media_type: MediaType::Game,
        title: details.title,
        parent_id: None,
        parent_title: None,
        season: None,
        episode: None,
        poster_path: details.poster,
        release_date: details.release_date,
        vote_average: details.rating,
        runtime: 0,
        authors: None,
    }
}
