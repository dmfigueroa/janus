use super::rules::{
    LineupError, LineupRejection, find_custom_target, find_target, resolve_complete_order,
    valid_watchlists, validate_custom_name,
};
use super::{LineupReference, storage};
use crate::features::watchlists::Watchlists;
use sea_orm::{DatabaseTransaction, TransactionTrait};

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

/// Runs a lineup write inside an `IMMEDIATE` transaction with seeded system lineups.
/// Commits idempotent system-lineup seeding even on domain rejections to match v1's
/// Drizzle transaction commit semantics and SQLite `sqlite_sequence` progression.
async fn with_seeded_lineups<T>(
    lists: &Watchlists,
    operation: impl AsyncFnOnce(
        &DatabaseTransaction,
        Vec<storage::StoredLineup>,
    ) -> Result<T, LineupError>,
) -> Result<T, LineupError> {
    let transaction = lists.0.begin_with_options(storage::immediate()).await?;
    let mut existing = storage::configured_lineups(&transaction).await?;
    let mut seeded = false;
    if !storage::has_all_system_lineups(&existing) {
        storage::seed_system_lineups_in(&transaction).await?;
        existing = storage::configured_lineups(&transaction).await?;
        seeded = true;
    }
    match operation(&transaction, existing).await {
        Ok(value) => {
            transaction.commit().await?;
            Ok(value)
        }
        Err(LineupError::Rejected(rejection)) => {
            if seeded {
                transaction.commit().await?;
            }
            Err(LineupError::Rejected(rejection))
        }
        Err(error) => Err(error),
    }
}

pub async fn create_custom_lineup(lists: &Watchlists, name: &str) -> Result<i64, LineupError> {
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
) -> Result<i64, LineupError> {
    with_seeded_lineups(lists, async move |transaction, existing| {
        let target_id = match input.id {
            Some(requested_id) => Some(
                find_custom_target(&existing, requested_id)
                    .ok_or_else(LineupRejection::not_found)?,
            ),
            None => None,
        };
        let trimmed_name = validate_custom_name(&input.name, &existing, target_id)?;
        if !valid_watchlists(transaction, &input.watchlist_ids).await? {
            return Err(
                LineupRejection::validation("One or more watchlists no longer exist.").into(),
            );
        }
        let lineup_id = match target_id {
            Some(id) => {
                storage::update_lineup_fields(transaction, id, Some(trimmed_name), None).await?;
                id
            }
            None => {
                let next_rank = existing
                    .iter()
                    .map(|entry| entry.identity().rank)
                    .max()
                    .unwrap_or(-1)
                    + 1;
                storage::insert_custom_lineup(transaction, trimmed_name, next_rank).await?
            }
        };
        storage::replace_members(
            transaction,
            lineup_id,
            &input.watchlist_ids,
            target_id.is_some(),
        )
        .await?;
        Ok(lineup_id)
    })
    .await
}

pub async fn update_lineup(
    lists: &Watchlists,
    reference: LineupReference,
    changes: LineupChanges,
) -> Result<(), LineupError> {
    with_seeded_lineups(lists, async move |transaction, existing| {
        let target = find_target(&existing, reference).ok_or_else(LineupRejection::not_found)?;
        if changes.name.is_none() && changes.enabled.is_none() {
            return Err(LineupRejection::validation("Provide a name or enabled state.").into());
        }
        if changes.name.is_some() && target.is_system() {
            return Err(LineupRejection::forbidden("Automatic lineups cannot be renamed.").into());
        }
        let trimmed_name = changes
            .name
            .as_deref()
            .map(|raw_name| validate_custom_name(raw_name, &existing, Some(target.identity().id)))
            .transpose()?;
        storage::update_lineup_fields(
            transaction,
            target.identity().id,
            trimmed_name,
            changes.enabled,
        )
        .await?;
        Ok(())
    })
    .await
}

pub async fn set_lineup_watchlists(
    lists: &Watchlists,
    reference: LineupReference,
    watchlist_ids: &[i64],
) -> Result<(), LineupError> {
    if matches!(reference, LineupReference::System(_)) {
        return Err(LineupRejection::forbidden("Automatic lineup membership is dynamic.").into());
    }
    with_seeded_lineups(lists, async move |transaction, existing| {
        let target = find_target(&existing, reference).ok_or_else(LineupRejection::not_found)?;
        if !valid_watchlists(transaction, watchlist_ids).await? {
            return Err(
                LineupRejection::validation("Watchlist IDs must be distinct and exist.").into(),
            );
        }
        storage::replace_members(transaction, target.identity().id, watchlist_ids, true).await?;
        Ok(())
    })
    .await
}

pub async fn delete_lineup(
    lists: &Watchlists,
    reference: LineupReference,
) -> Result<(), LineupError> {
    if matches!(reference, LineupReference::System(_)) {
        return Err(LineupRejection::forbidden("Automatic lineups cannot be deleted.").into());
    }
    with_seeded_lineups(lists, async move |transaction, existing| {
        let target = find_target(&existing, reference).ok_or_else(LineupRejection::not_found)?;
        storage::delete_lineup_row(transaction, target.identity().id).await?;
        Ok(())
    })
    .await
}

pub async fn reorder_lineups(
    lists: &Watchlists,
    references: &[LineupReference],
) -> Result<(), LineupError> {
    with_seeded_lineups(lists, async move |transaction, existing| {
        let ordered_ids = resolve_complete_order(&existing, references)
            .ok_or_else(|| LineupRejection::validation("Provide every lineup exactly once."))?;
        persist_order(transaction, &existing, &ordered_ids).await
    })
    .await
}

#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum LineupMoveDirection {
    Up,
    Down,
}

pub(crate) async fn move_lineup(
    lists: &Watchlists,
    reference: LineupReference,
    direction: LineupMoveDirection,
) -> Result<(), LineupError> {
    with_seeded_lineups(lists, async move |transaction, existing| {
        let index = existing
            .iter()
            .position(|entry| entry.reference() == reference)
            .ok_or_else(LineupRejection::not_found)?;
        let neighbor = match direction {
            LineupMoveDirection::Up => index.checked_sub(1),
            LineupMoveDirection::Down => (index + 1 < existing.len()).then_some(index + 1),
        };
        let Some(neighbor) = neighbor else {
            return Ok(());
        };
        let mut ordered_ids = existing
            .iter()
            .map(|entry| entry.identity().id)
            .collect::<Vec<_>>();
        ordered_ids.swap(index, neighbor);
        persist_order(transaction, &existing, &ordered_ids).await
    })
    .await
}

async fn persist_order(
    transaction: &DatabaseTransaction,
    existing: &[storage::StoredLineup],
    ordered_ids: &[i64],
) -> Result<(), LineupError> {
    let current_ranks = existing
        .iter()
        .map(|entry| (entry.identity().id, entry.identity().rank))
        .collect::<std::collections::HashMap<_, _>>();
    let updates: Vec<(i64, i64)> = ordered_ids
        .iter()
        .copied()
        .zip(0_i64..)
        .filter(|&(id, rank)| current_ranks.get(&id).copied() != Some(rank))
        .collect();
    storage::set_lineup_ranks(transaction, &updates).await?;
    Ok(())
}
