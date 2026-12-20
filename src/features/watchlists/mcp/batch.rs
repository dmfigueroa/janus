use crate::features::watchlists::{
    Watchlists,
    storage::{bump_revision, immediate},
};
use crate::integrations::provider::BoxFuture;
use sea_orm::{DatabaseTransaction, TransactionTrait};
use serde::Serialize;
use std::collections::HashSet;

pub(super) const INTERNAL_ERROR_MESSAGE: &str =
    "The operation failed unexpectedly. Verify its state before retrying.";

#[derive(Serialize)]
pub(super) struct BatchEnvelope<T> {
    pub(super) results: Vec<IndexedResult<T>>,
}

#[derive(Serialize)]
pub(super) struct IndexedResult<T> {
    pub(super) index: usize,
    #[serde(flatten)]
    pub(super) outcome: T,
}

pub(super) async fn run_transactional_batch<Item, Outcome, F>(
    lists: &Watchlists,
    label: &str,
    items: Vec<Result<Item, Outcome>>,
    mut execute: F,
    mut make_internal_error: impl FnMut(usize) -> Outcome,
    mut on_commit_failure: impl FnMut(usize, &mut Outcome),
) -> Vec<Outcome>
where
    F: for<'a> FnMut(
        &'a DatabaseTransaction,
        usize,
        Item,
        &'a mut HashSet<i64>,
    ) -> BoxFuture<'a, Outcome>,
{
    let fallback = |entries: Vec<Result<Item, Outcome>>,
                    error_fn: &mut dyn FnMut(usize) -> Outcome| {
        entries
            .into_iter()
            .enumerate()
            .map(|(index, entry)| entry.err().unwrap_or_else(|| error_fn(index)))
            .collect()
    };
    if !items.iter().any(Result::is_ok) {
        return fallback(items, &mut make_internal_error);
    }
    let transaction = match lists.0.begin_with_options(immediate()).await {
        Ok(transaction) => transaction,
        Err(error) => {
            eprintln!("MCP {label} transaction begin failed: {error}");
            return fallback(items, &mut make_internal_error);
        }
    };
    let mut touched = HashSet::new();
    let mut results = Vec::with_capacity(items.len());
    for (index, item) in items.into_iter().enumerate() {
        let outcome = match item {
            Err(rejected) => rejected,
            Ok(command) => execute(&transaction, index, command, &mut touched).await,
        };
        results.push(outcome);
    }
    for watchlist_id in touched {
        if let Err(error) = bump_revision(&transaction, watchlist_id).await {
            eprintln!("MCP {label} revision bump failed for watchlist {watchlist_id}: {error}");
        }
    }
    if let Err(error) = transaction.commit().await {
        eprintln!("MCP {label} commit failed: {error}");
        for (index, outcome) in results.iter_mut().enumerate() {
            on_commit_failure(index, outcome);
        }
    }
    results
}
