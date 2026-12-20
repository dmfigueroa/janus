use super::super::batch::run_transactional_batch;
use super::parse::Attempt;
use super::{BatchEntry, CreatedWatchlist, internal_error, render};
use crate::features::watchlists::{
    DeleteOutcome, SkipOutcome, Watchlists,
    delete::delete_watchlist_in,
    item_metadata::edit_watchlist_item_in,
    lifecycle::skip_watchlist_in,
    reorder::{ReorderOutcome, reorder_in},
    write::{
        SetWatchedOutcome, UpdateOutcome, create_watchlist_in, set_watched_in, update_watchlist_in,
    },
};
use sea_orm::ConnectionTrait;
use serde_json::Value;
use std::collections::HashSet;

pub(super) async fn run_batch(
    lists: &Watchlists,
    attempts: Vec<Result<Attempt, BatchEntry>>,
) -> Value {
    let results = run_transactional_batch(
        lists,
        "batch",
        attempts,
        |transaction, index, attempt, touched| {
            Box::pin(run_attempt(transaction, attempt, index, touched))
        },
        |_| internal_error(),
        |_, entry| {
            if entry.is_success() {
                *entry = internal_error();
            }
        },
    )
    .await;
    render(results)
}

async fn run_attempt<C: ConnectionTrait>(
    connection: &C,
    attempt: Attempt,
    index: usize,
    touched: &mut HashSet<i64>,
) -> BatchEntry {
    match attempt {
        Attempt::Create(input) => match create_watchlist_in(connection, input).await {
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
        },
        Attempt::Update(changes) => {
            let watchlist_id = changes.watchlist_id;
            match update_watchlist_in(connection, changes).await {
                Ok(UpdateOutcome::Updated) => {
                    touched.insert(watchlist_id);
                    BatchEntry::done("updated", "Watchlist updated.")
                        .with_watchlist_id(watchlist_id)
                }
                Ok(UpdateOutcome::NotFound) => {
                    BatchEntry::failed("not_found", "Watchlist not found.")
                        .with_watchlist_id(watchlist_id)
                }
                Err(error) => {
                    eprintln!(
                        "MCP update failed for watchlist {watchlist_id}, batch entry {index}: {error}"
                    );
                    internal_error()
                }
            }
        }
        Attempt::Reorder {
            watchlist_id,
            reorder,
        } => {
            let (moved_id, ref_id) = (reorder.moved_item_id, reorder.reference_item_id);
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
                .with_moved_item_id(moved_id)
                .with_reference_item_id(ref_id)
        }
        Attempt::Edit(changes) => {
            let (watchlist_id, item_id) = (changes.watchlist_id(), changes.item_id());
            match edit_watchlist_item_in(connection, changes).await {
                Ok(UpdateOutcome::Updated) => {
                    touched.insert(watchlist_id);
                    BatchEntry::done("edited", "Watchlist item edited.")
                        .with_watchlist_id(watchlist_id)
                        .with_watchlist_item_id(item_id)
                }
                Ok(UpdateOutcome::NotFound) => {
                    BatchEntry::failed("not_found", "Watchlist item not found.")
                        .with_watchlist_id(watchlist_id)
                        .with_watchlist_item_id(item_id)
                }
                Err(error) => {
                    eprintln!(
                        "MCP edit failed for watchlist {watchlist_id}, item {item_id}, batch entry {index}: {error}"
                    );
                    internal_error()
                }
            }
        }
        Attempt::Watched(update) => {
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
                    BatchEntry::failed("not_found", "Item not found.")
                        .with_watchlist_item_id(item_id)
                }
                Err(error) => {
                    eprintln!(
                        "MCP set watched failed for item {item_id}, batch entry {index}: {error}"
                    );
                    internal_error()
                }
            }
        }
        Attempt::Skip(watchlist_id) => match skip_watchlist_in(connection, watchlist_id).await {
            Ok(SkipOutcome::Skipped) => {
                touched.insert(watchlist_id);
                BatchEntry::done("skipped", "Watchlist skipped.").with_watchlist_id(watchlist_id)
            }
            Ok(SkipOutcome::NotFound) => BatchEntry::failed("not_found", "Watchlist not found.")
                .with_watchlist_id(watchlist_id),
            Ok(SkipOutcome::Paused) => {
                BatchEntry::failed("validation_error", "Paused watchlists cannot be skipped.")
                    .with_watchlist_id(watchlist_id)
            }
            Err(error) => {
                eprintln!(
                    "MCP skip failed for watchlist {watchlist_id}, batch entry {index}: {error}"
                );
                internal_error()
            }
        },
        Attempt::Delete(watchlist_id) => {
            match delete_watchlist_in(connection, watchlist_id).await {
                Ok(DeleteOutcome::Deleted) => BatchEntry::done("deleted", "Watchlist deleted.")
                    .with_watchlist_id(watchlist_id),
                Ok(DeleteOutcome::NotFound) => {
                    BatchEntry::failed("not_found", "Watchlist not found.")
                        .with_watchlist_id(watchlist_id)
                }
                Err(error) => {
                    eprintln!(
                        "MCP delete failed for watchlist {watchlist_id}, batch entry {index}: {error}"
                    );
                    internal_error()
                }
            }
        }
    }
}
