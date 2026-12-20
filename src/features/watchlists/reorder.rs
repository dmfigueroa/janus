use super::custom_ranks;
use super::storage::{bump_revision, immediate};
use super::{ItemOrderMode, Watchlists};
use crate::database::entities::watchlist_items;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QuerySelect, TransactionTrait,
};
use serde::Deserialize;

/// A move within one watchlist, evaluated against its complete stored order.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reorder {
    pub moved_item_id: i64,
    pub reference_item_id: i64,
    pub position: ReorderPosition,
}

/// Placement relative to the reference item.
#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ReorderPosition {
    Before,
    After,
}

/// Expected rejection of a reorder against current watchlist state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReorderFailure {
    NotFound,
    NotCustomMode,
    InvalidReorder,
    InvalidItem,
    InvalidReference,
}
impl ReorderFailure {
    pub fn code(self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::NotCustomMode => "not_custom_mode",
            Self::InvalidReorder => "invalid_reorder",
            Self::InvalidItem => "invalid_item",
            Self::InvalidReference => "invalid_reference",
        }
    }
    pub fn message(self) -> &'static str {
        match self {
            Self::NotFound => "Watchlist not found.",
            Self::NotCustomMode => "Reordering is only available in custom mode",
            Self::InvalidReorder => "Moved item and reference item must differ",
            Self::InvalidItem => "Moved item does not belong to this watchlist",
            Self::InvalidReference => "Reference item does not belong to this watchlist",
        }
    }
}
/// The authoritative domain outcome, independent of its transport representation.
pub enum ReorderOutcome {
    Reordered,
    Rejected(ReorderFailure),
}
impl Watchlists {
    /// Atomically applies a move, returning expected domain rejections separately.
    ///
    /// # Errors
    /// Returns database failures, including lock contention and failed commits.
    pub async fn reorder(&self, id: i64, input: Reorder) -> Result<ReorderOutcome, DbErr> {
        if input.moved_item_id == input.reference_item_id {
            return Ok(ReorderOutcome::Rejected(ReorderFailure::InvalidReorder));
        }
        let transaction = self.0.begin_with_options(immediate()).await?;
        let outcome = reorder_in(&transaction, id, input).await?;
        if matches!(outcome, ReorderOutcome::Reordered) {
            bump_revision(&transaction, id).await?;
            transaction.commit().await?;
        }
        Ok(outcome)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ReorderPlan {
    Noop,
    DenseShift {
        low: i64,
        high: i64,
        delta: i64,
        moved_id: i64,
        moved_rank: i64,
    },
    Renumber(Vec<(i64, i64)>),
}

pub(crate) fn plan_reorder(
    items: &[(i64, Option<i64>)],
    input: &Reorder,
) -> Result<ReorderPlan, ReorderFailure> {
    if input.moved_item_id == input.reference_item_id {
        return Err(ReorderFailure::InvalidReorder);
    }
    let dense = custom_ranks::is_dense(items.iter().map(|&(_, rank)| rank));
    let Some(source_index) = items
        .iter()
        .position(|(item_id, _)| *item_id == input.moved_item_id)
    else {
        return Err(ReorderFailure::InvalidItem);
    };
    let mut reordered = items.to_vec();
    let moved = reordered.remove(source_index);
    let Some(reference_index) = reordered
        .iter()
        .position(|(item_id, _)| *item_id == input.reference_item_id)
    else {
        return Err(ReorderFailure::InvalidReference);
    };
    let destination_index = reference_index + usize::from(input.position == ReorderPosition::After);
    if dense {
        if source_index == destination_index {
            return Ok(ReorderPlan::Noop);
        }
        let (low, high, delta) = if source_index < destination_index {
            (
                source_index as i64 + 2,
                destination_index as i64 + 1,
                -1_i64,
            )
        } else {
            (destination_index as i64 + 1, source_index as i64, 1_i64)
        };
        return Ok(ReorderPlan::DenseShift {
            low,
            high,
            delta,
            moved_id: input.moved_item_id,
            moved_rank: destination_index as i64 + 1,
        });
    }
    reordered.insert(destination_index, moved);
    let changed_ranks = reordered
        .iter()
        .zip(1_i64..)
        .filter_map(|((item_id, current_rank), next_rank)| {
            (*current_rank != Some(next_rank)).then_some((*item_id, next_rank))
        })
        .collect();
    Ok(ReorderPlan::Renumber(changed_ranks))
}

pub(crate) async fn reorder_in<C: ConnectionTrait>(
    transaction: &C,
    id: i64,
    input: Reorder,
) -> Result<ReorderOutcome, DbErr> {
    if input.moved_item_id == input.reference_item_id {
        return Ok(ReorderOutcome::Rejected(ReorderFailure::InvalidReorder));
    }
    let Some(mode) = super::storage::item_order_mode(transaction, id).await? else {
        return Ok(ReorderOutcome::Rejected(ReorderFailure::NotFound));
    };
    if mode != ItemOrderMode::Custom {
        return Ok(ReorderOutcome::Rejected(ReorderFailure::NotCustomMode));
    }
    let items: Vec<(i64, Option<i64>)> = mode
        .apply_order(
            watchlist_items::Entity::find()
                .select_only()
                .columns([
                    watchlist_items::Column::Id,
                    watchlist_items::Column::CustomRank,
                ])
                .filter(watchlist_items::Column::WatchlistId.eq(id)),
        )
        .into_tuple()
        .all(transaction)
        .await?;
    let plan = match plan_reorder(&items, &input) {
        Ok(plan) => plan,
        Err(failure) => return Ok(ReorderOutcome::Rejected(failure)),
    };
    match plan {
        ReorderPlan::Noop => {}
        ReorderPlan::DenseShift {
            low,
            high,
            delta,
            moved_id,
            moved_rank,
        } => {
            custom_ranks::shift_range(transaction, id, low, high, delta).await?;
            custom_ranks::set_single(transaction, id, moved_id, moved_rank).await?;
        }
        ReorderPlan::Renumber(changed_ranks) => {
            custom_ranks::assign_chunked(transaction, id, &changed_ranks).await?;
        }
    }
    Ok(ReorderOutcome::Reordered)
}

#[cfg(test)]
#[path = "reorder_tests.rs"]
mod tests;
