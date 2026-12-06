use super::super::id_batch;
use super::envelopes::{BatchEntry, CreatedWatchlist, internal_error, render};
use super::parse::Attempt;
use crate::features::watchlists::{
    Watchlists,
    item_metadata::WatchlistItemChanges,
    reorder::{Reorder, ReorderOutcome},
    write::{NewWatchlist, SetWatched, SetWatchedOutcome, UpdateOutcome, WatchlistChanges},
};
use serde_json::Value;

pub(super) async fn run_batch(lists: &Watchlists, attempts: Vec<Attempt>) -> Value {
    let mut results = Vec::with_capacity(attempts.len());
    for (index, attempt) in attempts.into_iter().enumerate() {
        results.push(run_attempt(lists, attempt, index).await);
    }
    render(results)
}

async fn run_attempt(lists: &Watchlists, attempt: Attempt, index: usize) -> BatchEntry {
    match attempt {
        Attempt::Create(attempt) => create_entry(lists, attempt, index).await,
        Attempt::Update(attempt) => update_entry(lists, attempt, index).await,
        Attempt::Reorder {
            watchlist_id,
            reorder,
        } => reorder_entry(lists, watchlist_id, reorder, index).await,
        Attempt::Edit(attempt) => edit_entry(lists, attempt, index).await,
        Attempt::Watched(attempt) => watched_entry(lists, attempt, index).await,
        Attempt::Skip(watchlist_id) => id_batch::skip_entry(lists, watchlist_id, index).await,
        Attempt::Delete(attempt) => id_batch::delete_entry(lists, attempt, index).await,
        Attempt::Rejected(result) => result,
    }
}

async fn create_entry(lists: &Watchlists, input: NewWatchlist, index: usize) -> BatchEntry {
    match lists.create_watchlist(input).await {
        Ok(watchlist) => {
            BatchEntry::done("created", "Watchlist created.").with_watchlist(CreatedWatchlist {
                id: watchlist.id,
                name: watchlist.name,
                description: watchlist.description,
                item_order_mode: watchlist.item_order_mode.as_str(),
            })
        }
        Err(error) => {
            eprintln!("MCP create failed for batch entry {index}: {error}");
            internal_error()
        }
    }
}

async fn update_entry(lists: &Watchlists, changes: WatchlistChanges, index: usize) -> BatchEntry {
    let watchlist_id = changes.watchlist_id;
    match lists.update_watchlist(changes).await {
        Ok(UpdateOutcome::Updated) => {
            BatchEntry::done("updated", "Watchlist updated.").with_watchlist_id(watchlist_id)
        }
        Ok(UpdateOutcome::NotFound) => {
            BatchEntry::failed("not_found", "Watchlist not found.").with_watchlist_id(watchlist_id)
        }
        Err(error) => {
            eprintln!(
                "MCP update failed for watchlist {watchlist_id}, batch entry {index}: {error}"
            );
            internal_error()
        }
    }
}

async fn reorder_entry(
    lists: &Watchlists,
    watchlist_id: i64,
    reorder: Reorder,
    index: usize,
) -> BatchEntry {
    let moved_item_id = reorder.moved_item_id;
    let reference_item_id = reorder.reference_item_id;
    let outcome = match lists.reorder(watchlist_id, reorder).await {
        Ok(ReorderOutcome::Reordered) => {
            BatchEntry::done("reordered", "Watchlist items reordered.")
        }
        Ok(ReorderOutcome::Rejected(failure)) => {
            BatchEntry::failed(failure.code(), failure.message())
        }
        Err(error) => {
            eprintln!(
                "MCP reorder failed for watchlist {watchlist_id}, batch entry {index}: {error}"
            );
            return internal_error();
        }
    };
    outcome
        .with_watchlist_id(watchlist_id)
        .with_moved_item_id(moved_item_id)
        .with_reference_item_id(reference_item_id)
}

async fn edit_entry(lists: &Watchlists, changes: WatchlistItemChanges, index: usize) -> BatchEntry {
    let watchlist_id = changes.watchlist_id();
    let item_id = changes.item_id();
    match lists.edit_watchlist_item(changes).await {
        Ok(UpdateOutcome::Updated) => BatchEntry::done("edited", "Watchlist item edited.")
            .with_watchlist_id(watchlist_id)
            .with_watchlist_item_id(item_id),
        Ok(UpdateOutcome::NotFound) => BatchEntry::failed("not_found", "Watchlist item not found.")
            .with_watchlist_id(watchlist_id)
            .with_watchlist_item_id(item_id),
        Err(error) => {
            eprintln!(
                "MCP edit failed for watchlist {watchlist_id}, item {item_id}, batch entry {index}: {error}"
            );
            internal_error()
        }
    }
}

async fn watched_entry(lists: &Watchlists, update: SetWatched, index: usize) -> BatchEntry {
    let item_id = update.item_id;
    match lists.set_watched(update).await {
        Ok(SetWatchedOutcome::Updated { .. } | SetWatchedOutcome::Unchanged { .. }) => {
            BatchEntry::done("watched_updated", "Watchlist item watched state updated.")
                .with_watchlist_item_id(item_id)
        }
        Ok(SetWatchedOutcome::NotFound) => {
            BatchEntry::failed("not_found", "Item not found.").with_watchlist_item_id(item_id)
        }
        Err(error) => {
            eprintln!("MCP set watched failed for item {item_id}, batch entry {index}: {error}");
            internal_error()
        }
    }
}
