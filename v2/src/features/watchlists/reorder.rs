use super::{ItemOrderMode, Watchlists};
use sea_orm::{ConnectionTrait, DbBackend, DbErr, Statement, TransactionTrait};
use serde::Deserialize;

/// A move within one watchlist, evaluated against its complete stored order.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reorder {
    pub moved_item_id: i64,
    pub reference_item_id: i64,
    pub position: ReorderPosition,
}
fn statement(sql: &str, values: Vec<sea_orm::Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Sqlite, sql, values)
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
        let transaction = self.0.begin().await?;
        // Acquire the SQLite writer lock before reading; never retry an ambiguous commit.
        let Some(mode) = super::storage::lock_watchlist_mode(&transaction, id).await? else {
            return Ok(ReorderOutcome::Rejected(ReorderFailure::NotFound));
        };
        if mode != ItemOrderMode::Custom {
            return Ok(ReorderOutcome::Rejected(ReorderFailure::NotCustomMode));
        }
        let mut items = transaction
            .query_all_raw(statement(
                &format!(
                    "SELECT id, custom_rank FROM watchlist_items WHERE watchlist_id=? ORDER BY {}",
                    mode.order_sql()
                ),
                vec![id.into()],
            ))
            .await?
            .iter()
            .map(|row| {
                Ok((
                    row.try_get::<i64>("", "id")?,
                    row.try_get::<Option<i64>>("", "custom_rank")?,
                ))
            })
            .collect::<Result<Vec<_>, DbErr>>()?;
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
        let destination_index =
            reference_index + usize::from(input.position == ReorderPosition::After);
        items.insert(destination_index, moved);
        let changed_ranks = items
            .iter()
            .enumerate()
            .filter_map(|(index, (item_id, current_rank))| {
                let next_rank = (index + 1) as i64;
                (*current_rank != Some(next_rank)).then_some((*item_id, next_rank))
            })
            .collect::<Vec<_>>();
        assign_custom_ranks(&transaction, id, &changed_ranks).await?;
        transaction.commit().await?;
        Ok(ReorderOutcome::Reordered)
    }
}

/// Each pair binds twice in `CASE` and once in `IN`, plus the watchlist id.
/// 300 pairs stay under SQLite's default limit of 999 variables.
const RANKS_PER_UPDATE: usize = 300;

async fn assign_custom_ranks<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    ranks: &[(i64, i64)],
) -> Result<(), DbErr> {
    for chunk in ranks.chunks(RANKS_PER_UPDATE) {
        let case_arms = vec!["WHEN ? THEN ?"; chunk.len()].join(" ");
        let placeholders = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "UPDATE watchlist_items SET custom_rank=CASE id {case_arms} END \
             WHERE watchlist_id=? AND id IN ({placeholders})"
        );
        let mut values = Vec::with_capacity(chunk.len() * 3 + 1);
        for (item_id, rank) in chunk {
            values.push((*item_id).into());
            values.push((*rank).into());
        }
        values.push(watchlist_id.into());
        values.extend(chunk.iter().map(|(item_id, _)| (*item_id).into()));
        database.execute_raw(statement(&sql, values)).await?;
    }
    Ok(())
}
