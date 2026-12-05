use super::super::id_batch;
use super::envelopes::{BatchEntry, CreatedWatchlist, internal_error, render};
use super::parse::{
    Attempt, CreateAttempt, EditAttempt, ReorderAttempt, UpdateAttempt, WatchedAttempt,
};
use crate::features::watchlists::{
    Watchlists,
    reorder::ReorderOutcome,
    write::{SetWatchedOutcome, UpdateOutcome},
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
        Attempt::Reorder(attempt) => reorder_entry(lists, attempt, index).await,
        Attempt::Edit(attempt) => edit_entry(lists, attempt, index).await,
        Attempt::Watched(attempt) => watched_entry(lists, attempt, index).await,
        Attempt::Skip(watchlist_id) => id_batch::skip_entry(lists, watchlist_id, index).await,
        Attempt::Delete(attempt) => id_batch::delete_entry(lists, attempt, index).await,
    }
}

async fn create_entry(lists: &Watchlists, attempt: CreateAttempt, index: usize) -> BatchEntry {
    let input = match attempt {
        CreateAttempt::Ready(input) => input,
        CreateAttempt::Invalid(message) => {
            return BatchEntry::failed("validation_error", message);
        }
    };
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

async fn update_entry(lists: &Watchlists, attempt: UpdateAttempt, index: usize) -> BatchEntry {
    let changes = match attempt {
        UpdateAttempt::Ready(changes) => changes,
        UpdateAttempt::Invalid {
            watchlist_id,
            message,
        } => {
            return with_optional_watchlist_id(
                BatchEntry::failed("validation_error", message),
                watchlist_id,
            );
        }
    };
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

async fn reorder_entry(lists: &Watchlists, attempt: ReorderAttempt, index: usize) -> BatchEntry {
    let ReorderAttempt {
        watchlist_id,
        moved_item_id,
        reference_item_id,
        reorder,
    } = attempt;
    let outcome = match (watchlist_id, reorder) {
        (Some(watchlist_id), Some(reorder)) => match lists.reorder(watchlist_id, reorder).await {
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
        },
        _ => BatchEntry::failed(
            "validation_error",
            "watchlistId, movedItemId, referenceItemId, and position are required.",
        ),
    };
    let mut outcome = outcome;
    if let Some(watchlist_id) = watchlist_id {
        outcome = outcome.with_watchlist_id(watchlist_id);
    }
    if let Some(moved_item_id) = moved_item_id {
        outcome = outcome.with_moved_item_id(moved_item_id);
    }
    if let Some(reference_item_id) = reference_item_id {
        outcome = outcome.with_reference_item_id(reference_item_id);
    }
    outcome
}

async fn edit_entry(lists: &Watchlists, attempt: EditAttempt, index: usize) -> BatchEntry {
    let changes = match attempt {
        EditAttempt::Ready(changes) => changes,
        EditAttempt::Invalid {
            watchlist_id,
            item_id,
            message,
        } => {
            return with_edit_ids(
                BatchEntry::failed("validation_error", message),
                watchlist_id,
                item_id,
            );
        }
    };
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

async fn watched_entry(lists: &Watchlists, attempt: WatchedAttempt, index: usize) -> BatchEntry {
    let update = match attempt {
        WatchedAttempt::Ready(update) => update,
        WatchedAttempt::Invalid { item_id } => {
            return with_optional_item_id(
                BatchEntry::failed(
                    "validation_error",
                    "watchlistItemId and isWatched are required.",
                ),
                item_id,
            );
        }
        WatchedAttempt::NotFound => return BatchEntry::failed("not_found", "Item not found."),
    };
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

fn with_optional_watchlist_id(outcome: BatchEntry, watchlist_id: Option<i64>) -> BatchEntry {
    match watchlist_id {
        Some(watchlist_id) => outcome.with_watchlist_id(watchlist_id),
        None => outcome,
    }
}

fn with_optional_item_id(outcome: BatchEntry, item_id: Option<i64>) -> BatchEntry {
    match item_id {
        Some(item_id) => outcome.with_watchlist_item_id(item_id),
        None => outcome,
    }
}

fn with_edit_ids(
    outcome: BatchEntry,
    watchlist_id: Option<i64>,
    item_id: Option<i64>,
) -> BatchEntry {
    with_optional_item_id(with_optional_watchlist_id(outcome, watchlist_id), item_id)
}
