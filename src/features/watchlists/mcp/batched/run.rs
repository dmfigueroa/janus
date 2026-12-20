use super::super::common::run_transactional_batch;
use super::{BatchEntry, CreatedWatchlist, internal_error, parse::Attempt, render};
use crate::features::watchlists::{
    DeleteOutcome, SkipOutcome, Watchlists,
    item_metadata::edit_watchlist_item_in,
    lifecycle::skip_watchlist_in,
    reorder::{ReorderOutcome, reorder_in},
    write::{
        SetWatchedOutcome, UpdateOutcome, create_watchlist_in, delete_watchlist_in, set_watched_in,
        update_watchlist_in,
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

fn log_internal(context: &str, index: usize, error: impl std::fmt::Display) -> BatchEntry {
    eprintln!("MCP {context} failed for batch entry {index}: {error}");
    internal_error()
}

async fn run_attempt<C: ConnectionTrait>(
    connection: &C,
    attempt: Attempt,
    index: usize,
    touched: &mut HashSet<i64>,
) -> BatchEntry {
    match attempt {
        Attempt::Create(input) => match create_watchlist_in(connection, input).await {
            Ok(w) => {
                BatchEntry::done("created", "Watchlist created.").with_watchlist(CreatedWatchlist {
                    id: w.id,
                    name: w.name,
                    description: w.description,
                    item_order_mode: w.item_order_mode.as_str(),
                })
            }
            Err(error) => log_internal("create", index, error),
        },
        Attempt::Update(changes) => {
            let id = changes.watchlist_id;
            match update_watchlist_in(connection, changes).await {
                Ok(UpdateOutcome::Updated) => {
                    touched.insert(id);
                    BatchEntry::done("updated", "Watchlist updated.")
                }
                Ok(UpdateOutcome::NotFound) => {
                    BatchEntry::failed("not_found", "Watchlist not found.")
                }
                Err(error) => return log_internal("update", index, error),
            }
            .with_watchlist_id(id)
        }
        Attempt::Reorder {
            watchlist_id,
            reorder,
        } => {
            let (moved_id, ref_id) = (reorder.moved_item_id, reorder.reference_item_id);
            match reorder_in(connection, watchlist_id, reorder).await {
                Ok(ReorderOutcome::Reordered) => {
                    touched.insert(watchlist_id);
                    BatchEntry::done("reordered", "Watchlist items reordered.")
                }
                Ok(ReorderOutcome::Rejected(f)) => BatchEntry::failed(f.code(), f.message()),
                Err(error) => return log_internal("reorder", index, error),
            }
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
                }
                Ok(UpdateOutcome::NotFound) => {
                    BatchEntry::failed("not_found", "Watchlist item not found.")
                }
                Err(error) => return log_internal("edit", index, error),
            }
            .with_watchlist_id(watchlist_id)
            .with_watchlist_item_id(item_id)
        }
        Attempt::Watched(update) => {
            let item_id = update.item_id;
            match set_watched_in(connection, update).await {
                Ok(SetWatchedOutcome::Updated { watchlist_id }) => {
                    touched.insert(watchlist_id);
                    BatchEntry::done("watched_updated", "Watchlist item watched state updated.")
                }
                Ok(SetWatchedOutcome::Unchanged { .. }) => {
                    BatchEntry::done("watched_updated", "Watchlist item watched state updated.")
                }
                Ok(SetWatchedOutcome::NotFound) => {
                    BatchEntry::failed("not_found", "Item not found.")
                }
                Err(error) => return log_internal("set watched", index, error),
            }
            .with_watchlist_item_id(item_id)
        }
        Attempt::Skip(id) => match skip_watchlist_in(connection, id).await {
            Ok(SkipOutcome::Skipped) => {
                touched.insert(id);
                BatchEntry::done("skipped", "Watchlist skipped.")
            }
            Ok(SkipOutcome::NotFound) => BatchEntry::failed("not_found", "Watchlist not found."),
            Ok(SkipOutcome::Paused) => {
                BatchEntry::failed("validation_error", "Paused watchlists cannot be skipped.")
            }
            Err(error) => return log_internal("skip", index, error),
        }
        .with_watchlist_id(id),
        Attempt::Delete(id) => match delete_watchlist_in(connection, id).await {
            Ok(DeleteOutcome::Deleted) => BatchEntry::done("deleted", "Watchlist deleted."),
            Ok(DeleteOutcome::NotFound) => BatchEntry::failed("not_found", "Watchlist not found."),
            Err(error) => return log_internal("delete", index, error),
        }
        .with_watchlist_id(id),
    }
}
