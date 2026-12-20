use super::item_order;
use super::storage::{bump_revision, immediate};
use super::{ItemOrderMode, Watchlists};
use crate::database::entities::watchlist_items::{Column, Entity};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QuerySelect, TransactionTrait,
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reorder {
    pub moved_item_id: i64,
    pub reference_item_id: i64,
    pub position: ReorderPosition,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ReorderPosition {
    Before,
    After,
}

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

pub enum ReorderOutcome {
    Reordered,
    Rejected(ReorderFailure),
}

impl Watchlists {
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
    let dense = item_order::is_dense(items.iter().map(|&(_, rank)| rank));
    let source_index = items
        .iter()
        .position(|(id, _)| *id == input.moved_item_id)
        .ok_or(ReorderFailure::InvalidItem)?;
    let mut reordered = items.to_vec();
    let moved = reordered.remove(source_index);
    let reference_index = reordered
        .iter()
        .position(|(id, _)| *id == input.reference_item_id)
        .ok_or(ReorderFailure::InvalidReference)?;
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
    let changed = reordered
        .iter()
        .zip(1_i64..)
        .filter_map(|((id, current), next)| (*current != Some(next)).then_some((*id, next)))
        .collect();
    Ok(ReorderPlan::Renumber(changed))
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
            Entity::find()
                .select_only()
                .columns([Column::Id, Column::CustomRank])
                .filter(Column::WatchlistId.eq(id)),
        )
        .into_tuple()
        .all(transaction)
        .await?;
    match plan_reorder(&items, &input) {
        Err(failure) => return Ok(ReorderOutcome::Rejected(failure)),
        Ok(ReorderPlan::Noop) => {}
        Ok(ReorderPlan::DenseShift {
            low,
            high,
            delta,
            moved_id,
            moved_rank,
        }) => {
            item_order::shift(transaction, id, low, Some(high), delta).await?;
            item_order::set_single(transaction, id, moved_id, moved_rank).await?;
        }
        Ok(ReorderPlan::Renumber(changed)) => {
            item_order::assign_chunked(transaction, id, &changed).await?
        }
    }
    Ok(ReorderOutcome::Reordered)
}

#[cfg(test)]
#[path = "reorder_tests.rs"]
mod tests;
