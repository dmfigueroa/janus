use super::super::id_batch;
use super::envelopes::{BatchEntry, CreatedWatchlist, internal_error, render};
use super::parse::Attempt;
use crate::features::watchlists::{
    Watchlists,
    item_metadata::{WatchlistItemChanges, edit_watchlist_item_in},
    reorder::{Reorder, ReorderOutcome, reorder_in},
    storage::{bump_revision, immediate},
    write::{
        NewWatchlist, SetWatched, SetWatchedOutcome, UpdateOutcome, WatchlistChanges,
        create_watchlist_in, set_watched_in, update_watchlist_in,
    },
};
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde_json::Value;
use std::collections::HashSet;

pub(super) async fn run_batch(lists: &Watchlists, attempts: Vec<Attempt>) -> Value {
    if !has_executable_attempts(&attempts) {
        return render(attempts_as_rejected_or_failed(attempts));
    }
    let transaction = match lists.0.begin_with_options(immediate()).await {
        Ok(transaction) => transaction,
        Err(error) => {
            eprintln!("MCP batch transaction begin failed: {error}");
            return render(attempts_as_rejected_or_failed(attempts));
        }
    };
    let mut touched = HashSet::new();
    let mut results = Vec::with_capacity(attempts.len());
    for (index, attempt) in attempts.into_iter().enumerate() {
        results.push(run_attempt(&transaction, attempt, index, &mut touched).await);
    }
    bump_touched_revisions(&transaction, touched).await;
    if let Err(error) = transaction.commit().await {
        eprintln!("MCP batch transaction commit failed: {error}");
        return render(fail_succeeded_entries(results));
    }
    render(results)
}

fn has_executable_attempts(attempts: &[Attempt]) -> bool {
    attempts
        .iter()
        .any(|attempt| !matches!(attempt, Attempt::Rejected(_)))
}

fn attempts_as_rejected_or_failed(attempts: Vec<Attempt>) -> Vec<BatchEntry> {
    attempts
        .into_iter()
        .map(|attempt| match attempt {
            Attempt::Rejected(result) => result,
            _ => internal_error(),
        })
        .collect()
}

fn fail_succeeded_entries(results: Vec<BatchEntry>) -> Vec<BatchEntry> {
    results
        .into_iter()
        .map(|entry| {
            if entry.is_success() {
                internal_error()
            } else {
                entry
            }
        })
        .collect()
}

async fn bump_touched_revisions<C: ConnectionTrait>(connection: &C, touched: HashSet<i64>) {
    for watchlist_id in touched {
        if let Err(error) = bump_revision(connection, watchlist_id).await {
            eprintln!("MCP batch revision bump failed for watchlist {watchlist_id}: {error}");
        }
    }
}

async fn run_attempt<C: ConnectionTrait>(
    connection: &C,
    attempt: Attempt,
    index: usize,
    touched: &mut HashSet<i64>,
) -> BatchEntry {
    match attempt {
        Attempt::Create(attempt) => create_entry(connection, attempt, index).await,
        Attempt::Update(attempt) => update_entry(connection, attempt, index, touched).await,
        Attempt::Reorder {
            watchlist_id,
            reorder,
        } => reorder_entry(connection, watchlist_id, reorder, index, touched).await,
        Attempt::Edit(attempt) => edit_entry(connection, attempt, index, touched).await,
        Attempt::Watched(attempt) => watched_entry(connection, attempt, index, touched).await,
        Attempt::Skip(watchlist_id) => {
            id_batch::skip_entry_in(connection, watchlist_id, index, touched).await
        }
        Attempt::Delete(attempt) => id_batch::delete_entry_in(connection, attempt, index).await,
        Attempt::Rejected(result) => result,
    }
}

async fn create_entry<C: ConnectionTrait>(
    connection: &C,
    input: NewWatchlist,
    index: usize,
) -> BatchEntry {
    match create_watchlist_in(connection, input).await {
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

async fn update_entry<C: ConnectionTrait>(
    connection: &C,
    changes: WatchlistChanges,
    index: usize,
    touched: &mut HashSet<i64>,
) -> BatchEntry {
    let watchlist_id = changes.watchlist_id;
    match update_watchlist_in(connection, changes).await {
        Ok(UpdateOutcome::Updated) => {
            touched.insert(watchlist_id);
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

async fn reorder_entry<C: ConnectionTrait>(
    connection: &C,
    watchlist_id: i64,
    reorder: Reorder,
    index: usize,
    touched: &mut HashSet<i64>,
) -> BatchEntry {
    let moved_item_id = reorder.moved_item_id;
    let reference_item_id = reorder.reference_item_id;
    let outcome = match reorder_in(connection, watchlist_id, reorder).await {
        Ok(ReorderOutcome::Reordered) => {
            touched.insert(watchlist_id);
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

async fn edit_entry<C: ConnectionTrait>(
    connection: &C,
    changes: WatchlistItemChanges,
    index: usize,
    touched: &mut HashSet<i64>,
) -> BatchEntry {
    let watchlist_id = changes.watchlist_id();
    let item_id = changes.item_id();
    match edit_watchlist_item_in(connection, changes).await {
        Ok(UpdateOutcome::Updated) => {
            touched.insert(watchlist_id);
            BatchEntry::done("edited", "Watchlist item edited.")
                .with_watchlist_id(watchlist_id)
                .with_watchlist_item_id(item_id)
        }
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

async fn watched_entry<C: ConnectionTrait>(
    connection: &C,
    update: SetWatched,
    index: usize,
    touched: &mut HashSet<i64>,
) -> BatchEntry {
    let item_id = update.item_id;
    match set_watched_in(connection, update).await {
        Ok(SetWatchedOutcome::Updated { watchlist_id }) => {
            touched.insert(watchlist_id);
            BatchEntry::done("watched_updated", "Watchlist item watched state updated.")
                .with_watchlist_item_id(item_id)
        }
        Ok(SetWatchedOutcome::Unchanged { .. }) => {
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
