use super::storage::bump_revision;
use super::{ItemOrderMode, Watchlists};
use crate::database::entities::watchlist_items;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QuerySelect,
    SqliteTransactionMode, TransactionOptions, TransactionTrait,
    sea_query::{CaseStatement, Expr, ExprTrait},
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
#[derive(Clone, Copy)]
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
        let transaction = self
            .0
            .begin_with_options(TransactionOptions {
                sqlite_transaction_mode: Some(SqliteTransactionMode::Immediate),
                ..TransactionOptions::default()
            })
            .await?;
        let outcome = reorder_in(&transaction, id, input).await?;
        if matches!(outcome, ReorderOutcome::Reordered) {
            bump_revision(&transaction, id).await?;
            transaction.commit().await?;
        }
        Ok(outcome)
    }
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
    let mut items: Vec<(i64, Option<i64>)> = mode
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
    let dense = items
        .iter()
        .enumerate()
        .all(|(index, (_, rank))| *rank == Some(index as i64 + 1));
    let Some(source_index) = items
        .iter()
        .position(|(item_id, _)| *item_id == input.moved_item_id)
    else {
        return Ok(ReorderOutcome::Rejected(ReorderFailure::InvalidItem));
    };
    let moved = items.remove(source_index);
    let Some(reference_index) = items
        .iter()
        .position(|(item_id, _)| *item_id == input.reference_item_id)
    else {
        return Ok(ReorderOutcome::Rejected(ReorderFailure::InvalidReference));
    };
    let destination_index = reference_index + usize::from(input.position == ReorderPosition::After);
    if dense {
        shift_dense_move(
            transaction,
            id,
            input.moved_item_id,
            source_index,
            destination_index,
        )
        .await?;
    } else {
        items.insert(destination_index, moved);
        let changed_ranks = items
            .iter()
            .zip(1_i64..)
            .filter_map(|((item_id, current_rank), next_rank)| {
                (*current_rank != Some(next_rank)).then_some((*item_id, next_rank))
            })
            .collect::<Vec<_>>();
        assign_custom_ranks(transaction, id, &changed_ranks).await?;
    }
    Ok(ReorderOutcome::Reordered)
}

const RANK_UPDATE_CHUNK_SIZE: usize = 400;

async fn shift_dense_move<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    moved_item_id: i64,
    source_index: usize,
    destination_index: usize,
) -> Result<(), DbErr> {
    if source_index == destination_index {
        return Ok(());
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
    watchlist_items::Entity::update_many()
        .col_expr(
            watchlist_items::Column::CustomRank,
            Expr::col(watchlist_items::Column::CustomRank).add(delta),
        )
        .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
        .filter(watchlist_items::Column::CustomRank.gte(low))
        .filter(watchlist_items::Column::CustomRank.lte(high))
        .exec(database)
        .await?;
    watchlist_items::Entity::update_many()
        .col_expr(
            watchlist_items::Column::CustomRank,
            Expr::val(destination_index as i64 + 1),
        )
        .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
        .filter(watchlist_items::Column::Id.eq(moved_item_id))
        .exec(database)
        .await?;
    Ok(())
}

async fn assign_custom_ranks<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    ranks: &[(i64, i64)],
) -> Result<(), DbErr> {
    for chunk in ranks.chunks(RANK_UPDATE_CHUNK_SIZE) {
        let mut case = CaseStatement::new();
        for &(item_id, rank) in chunk {
            case = case.case(Expr::col(watchlist_items::Column::Id).eq(item_id), rank);
        }
        watchlist_items::Entity::update_many()
            .col_expr(watchlist_items::Column::CustomRank, case.into())
            .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
            .filter(watchlist_items::Column::Id.is_in(chunk.iter().map(|&(item_id, _)| item_id)))
            .exec(database)
            .await?;
    }
    Ok(())
}
