use super::rules::{
    LineupRejection, find_custom_target, find_target, resolve_complete_order, valid_watchlists,
    validate_custom_name,
};
use super::{LineupReference, storage};
use crate::features::watchlists::Watchlists;
use sea_orm::{DatabaseTransaction, DbErr, TransactionTrait};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveCustomLineup {
    pub id: Option<i64>,
    pub name: String,
    pub watchlist_ids: Vec<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineupChanges {
    pub name: Option<String>,
    pub enabled: Option<bool>,
}

/// Commits idempotent system-lineup seeding before returning a domain rejection to match
/// v1's Drizzle transaction commit semantics and SQLite `sqlite_sequence` progression.
async fn reject<T>(
    transaction: DatabaseTransaction,
    rejection: LineupRejection,
) -> Result<Result<T, LineupRejection>, DbErr> {
    transaction.commit().await?;
    Ok(Err(rejection))
}

pub async fn create_custom_lineup(
    lists: &Watchlists,
    name: &str,
) -> Result<Result<i64, LineupRejection>, DbErr> {
    save_custom_lineup(
        lists,
        SaveCustomLineup {
            id: None,
            name: name.to_owned(),
            watchlist_ids: Vec::new(),
        },
    )
    .await
}

pub async fn save_custom_lineup(
    lists: &Watchlists,
    input: SaveCustomLineup,
) -> Result<Result<i64, LineupRejection>, DbErr> {
    let transaction = lists.0.begin_with_options(storage::immediate()).await?;
    storage::seed_system_lineups_in(&transaction).await?;
    let existing = storage::configured_lineups(&transaction).await?;

    let target_id = if let Some(requested_id) = input.id {
        let Some(found) = find_custom_target(&existing, requested_id) else {
            return reject(transaction, LineupRejection::not_found()).await;
        };
        Some(found)
    } else {
        None
    };

    let trimmed_name = match validate_custom_name(&input.name, &existing, target_id) {
        Ok(name) => name,
        Err(rejection) => return reject(transaction, rejection).await,
    };

    if !valid_watchlists(&transaction, &input.watchlist_ids).await? {
        return reject(
            transaction,
            LineupRejection::validation("One or more watchlists no longer exist."),
        )
        .await;
    }

    let lineup_id = if let Some(id) = target_id {
        storage::update_lineup_fields(&transaction, id, Some(trimmed_name), None).await?;
        id
    } else {
        let next_rank = existing
            .iter()
            .map(|entry| entry.identity().rank)
            .max()
            .unwrap_or(-1)
            + 1;
        storage::insert_custom_lineup(&transaction, trimmed_name, next_rank).await?
    };

    storage::replace_members(&transaction, lineup_id, &input.watchlist_ids).await?;
    transaction.commit().await?;
    Ok(Ok(lineup_id))
}

pub async fn update_lineup(
    lists: &Watchlists,
    reference: LineupReference,
    changes: LineupChanges,
) -> Result<Result<(), LineupRejection>, DbErr> {
    let transaction = lists.0.begin_with_options(storage::immediate()).await?;
    storage::seed_system_lineups_in(&transaction).await?;
    let existing = storage::configured_lineups(&transaction).await?;

    let Some(target) = find_target(&existing, reference) else {
        return reject(transaction, LineupRejection::not_found()).await;
    };

    if changes.name.is_none() && changes.enabled.is_none() {
        return reject(
            transaction,
            LineupRejection::validation("Provide a name or enabled state."),
        )
        .await;
    }

    if changes.name.is_some() && target.is_system() {
        return reject(
            transaction,
            LineupRejection::forbidden("Automatic lineups cannot be renamed."),
        )
        .await;
    }

    let trimmed_name = match changes.name.as_deref() {
        Some(raw_name) => {
            match validate_custom_name(raw_name, &existing, Some(target.identity().id)) {
                Ok(name) => Some(name),
                Err(rejection) => return reject(transaction, rejection).await,
            }
        }
        None => None,
    };

    storage::update_lineup_fields(
        &transaction,
        target.identity().id,
        trimmed_name,
        changes.enabled,
    )
    .await?;
    transaction.commit().await?;
    Ok(Ok(()))
}

pub async fn set_lineup_watchlists(
    lists: &Watchlists,
    reference: LineupReference,
    watchlist_ids: &[i64],
) -> Result<Result<(), LineupRejection>, DbErr> {
    if matches!(reference, LineupReference::System(_)) {
        return Ok(Err(LineupRejection::forbidden(
            "Automatic lineup membership is dynamic.",
        )));
    }

    let transaction = lists.0.begin_with_options(storage::immediate()).await?;
    storage::seed_system_lineups_in(&transaction).await?;
    let existing = storage::configured_lineups(&transaction).await?;

    let Some(target) = find_target(&existing, reference) else {
        return reject(transaction, LineupRejection::not_found()).await;
    };

    if !valid_watchlists(&transaction, watchlist_ids).await? {
        return reject(
            transaction,
            LineupRejection::validation("Watchlist IDs must be distinct and exist."),
        )
        .await;
    }

    storage::replace_members(&transaction, target.identity().id, watchlist_ids).await?;
    transaction.commit().await?;
    Ok(Ok(()))
}

pub async fn delete_lineup(
    lists: &Watchlists,
    reference: LineupReference,
) -> Result<Result<(), LineupRejection>, DbErr> {
    if matches!(reference, LineupReference::System(_)) {
        return Ok(Err(LineupRejection::forbidden(
            "Automatic lineups cannot be deleted.",
        )));
    }

    let transaction = lists.0.begin_with_options(storage::immediate()).await?;
    storage::seed_system_lineups_in(&transaction).await?;
    let existing = storage::configured_lineups(&transaction).await?;

    let Some(target) = find_target(&existing, reference) else {
        return reject(transaction, LineupRejection::not_found()).await;
    };

    storage::delete_lineup_row(&transaction, target.identity().id).await?;
    transaction.commit().await?;
    Ok(Ok(()))
}

pub async fn reorder_lineups(
    lists: &Watchlists,
    references: &[LineupReference],
) -> Result<Result<(), LineupRejection>, DbErr> {
    let transaction = lists.0.begin_with_options(storage::immediate()).await?;
    storage::seed_system_lineups_in(&transaction).await?;
    let existing = storage::configured_lineups(&transaction).await?;

    let Some(ordered_ids) = resolve_complete_order(&existing, references) else {
        return reject(
            transaction,
            LineupRejection::validation("Provide every lineup exactly once."),
        )
        .await;
    };

    for (rank, lineup_id) in ordered_ids.into_iter().enumerate() {
        storage::set_lineup_rank(&transaction, lineup_id, rank as i64).await?;
    }
    transaction.commit().await?;
    Ok(Ok(()))
}
