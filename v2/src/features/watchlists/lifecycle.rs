use super::storage::{NEXT_ROTATION_POSITION, immediate};
use super::{ItemOrderMode, Watchlists};
use sea_orm::sea_query::Value;
use sea_orm::{ConnectionTrait, DbErr, QueryResult, TransactionTrait};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LifecycleOutcome {
    Updated,
    NotFound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipOutcome {
    Skipped,
    NotFound,
    Paused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardAction {
    Watched,
    Skip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RotateCard {
    pub watchlist_id: i64,
    pub item_id: i64,
    pub action: CardAction,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardReceipt {
    pub watchlist_id: i64,
    pub item_id: i64,
    pub action: CardAction,
    pub previous_position: Option<String>,
    pub applied_position: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RotateOutcome {
    Applied(CardReceipt),
    Inactive,
    Stale,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UndoCard {
    pub watchlist_id: i64,
    pub item_id: i64,
    pub action: CardAction,
    pub previous_position: Option<String>,
    pub applied_position: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UndoOutcome {
    Restored,
    Unavailable,
}

impl Watchlists {
    /// Stamps `paused_at` once. A later pause keeps that stamp and the rotation position.
    ///
    /// # Errors
    ///
    /// Returns database failures.
    pub async fn pause_watchlist(&self, watchlist_id: i64) -> Result<LifecycleOutcome, DbErr> {
        let updated = self
            .0
            .query_one_raw(super::storage::statement(
                "UPDATE watchlists \
                 SET paused_at=COALESCE(paused_at, CURRENT_TIMESTAMP), updated_at=CURRENT_TIMESTAMP \
                 WHERE id=? RETURNING id",
                vec![watchlist_id.into()],
            ))
            .await?;
        Ok(lifecycle_outcome(updated.is_some()))
    }

    /// Clears `paused_at` and leaves `last_watched_at` where it is.
    ///
    /// # Errors
    ///
    /// Returns database failures.
    pub async fn resume_watchlist(&self, watchlist_id: i64) -> Result<LifecycleOutcome, DbErr> {
        let updated = self
            .0
            .query_one_raw(super::storage::statement(
                "UPDATE watchlists SET paused_at=NULL, updated_at=CURRENT_TIMESTAMP \
                 WHERE id=? RETURNING id",
                vec![watchlist_id.into()],
            ))
            .await?;
        Ok(lifecycle_outcome(updated.is_some()))
    }

    /// Moves an unpaused watchlist to the back of the rotation. Items stay unwatched.
    ///
    /// # Errors
    ///
    /// Returns database failures, including a rejected recency write.
    pub async fn skip_watchlist(&self, watchlist_id: i64) -> Result<SkipOutcome, DbErr> {
        let transaction = self.0.begin_with_options(immediate()).await?;
        let Some(row) = transaction
            .query_one_raw(super::storage::statement(
                "SELECT paused_at FROM watchlists WHERE id=?",
                vec![watchlist_id.into()],
            ))
            .await?
        else {
            transaction.rollback().await?;
            return Ok(SkipOutcome::NotFound);
        };
        if nullable(&row, "paused_at")?.is_some() {
            transaction.rollback().await?;
            return Ok(SkipOutcome::Paused);
        }
        transaction
            .execute_raw(super::storage::statement(
                &format!(
                    "UPDATE watchlists SET last_watched_at={NEXT_ROTATION_POSITION}, \
                     updated_at=CURRENT_TIMESTAMP WHERE id=? AND paused_at IS NULL"
                ),
                vec![watchlist_id.into()],
            ))
            .await?;
        transaction.commit().await?;
        Ok(SkipOutcome::Skipped)
    }

    /// Watches or skips the offered next item and moves the watchlist to the back.
    ///
    /// Pause, a missing watchlist, or a next item that is no longer the offered
    /// one leaves the row unchanged.
    ///
    /// # Errors
    ///
    /// Returns database failures, including a rejected recency write.
    pub async fn rotate_card(&self, command: RotateCard) -> Result<RotateOutcome, DbErr> {
        let transaction = self.0.begin_with_options(immediate()).await?;
        let Some(watchlist) = transaction
            .query_one_raw(super::storage::statement(
                "SELECT paused_at, last_watched_at, item_order_mode FROM watchlists WHERE id=?",
                vec![command.watchlist_id.into()],
            ))
            .await?
        else {
            transaction.rollback().await?;
            return Ok(RotateOutcome::Inactive);
        };
        if nullable(&watchlist, "paused_at")?.is_some() {
            transaction.rollback().await?;
            return Ok(RotateOutcome::Inactive);
        }
        let mode =
            ItemOrderMode::from_stored(&watchlist.try_get::<String>("", "item_order_mode")?)?;
        let next_item = transaction
            .query_one_raw(super::storage::statement(
                &format!(
                    "SELECT id FROM watchlist_items \
                     WHERE watchlist_id=? AND is_watched=0 \
                     ORDER BY {} LIMIT 1",
                    mode.order_sql()
                ),
                vec![command.watchlist_id.into()],
            ))
            .await?;
        let next_id = next_item
            .as_ref()
            .map(|row| row.try_get::<i64>("", "id"))
            .transpose()?;
        if next_id != Some(command.item_id) {
            transaction.rollback().await?;
            return Ok(RotateOutcome::Stale);
        }
        if command.action == CardAction::Watched {
            transaction
                .execute_raw(super::storage::statement(
                    "UPDATE watchlist_items SET is_watched=1 WHERE id=? AND watchlist_id=?",
                    vec![command.item_id.into(), command.watchlist_id.into()],
                ))
                .await?;
        }
        let updated = transaction
            .query_one_raw(super::storage::statement(
                &format!(
                    "UPDATE watchlists SET last_watched_at={NEXT_ROTATION_POSITION}, \
                     updated_at=CURRENT_TIMESTAMP WHERE id=? RETURNING last_watched_at"
                ),
                vec![command.watchlist_id.into()],
            ))
            .await?
            .ok_or_else(|| DbErr::Custom("Rotation update returned no watchlist".to_owned()))?;
        let applied_position = updated
            .try_get::<String>("", "last_watched_at")
            .map_err(|_| DbErr::Custom("Rotation update returned no position".to_owned()))?;
        let receipt = CardReceipt {
            watchlist_id: command.watchlist_id,
            item_id: command.item_id,
            action: command.action,
            previous_position: nullable(&watchlist, "last_watched_at")?,
            applied_position,
        };
        transaction.commit().await?;
        Ok(RotateOutcome::Applied(receipt))
    }

    /// Restores the item and rotation position from a card receipt when nothing newer landed.
    ///
    /// # Errors
    ///
    /// Returns database failures.
    pub async fn undo_card(&self, receipt: UndoCard) -> Result<UndoOutcome, DbErr> {
        let transaction = self.0.begin_with_options(immediate()).await?;
        let Some(watchlist) = transaction
            .query_one_raw(super::storage::statement(
                "SELECT last_watched_at FROM watchlists WHERE id=?",
                vec![receipt.watchlist_id.into()],
            ))
            .await?
        else {
            transaction.rollback().await?;
            return Ok(UndoOutcome::Unavailable);
        };
        let Some(item) = transaction
            .query_one_raw(super::storage::statement(
                "SELECT is_watched FROM watchlist_items WHERE id=? AND watchlist_id=?",
                vec![receipt.item_id.into(), receipt.watchlist_id.into()],
            ))
            .await?
        else {
            transaction.rollback().await?;
            return Ok(UndoOutcome::Unavailable);
        };
        let position_matches = nullable(&watchlist, "last_watched_at")?.as_deref()
            == Some(receipt.applied_position.as_str());
        let item_matches =
            receipt.action == CardAction::Skip || item.try_get::<i64>("", "is_watched")? == 1;
        if !position_matches || !item_matches {
            transaction.rollback().await?;
            return Ok(UndoOutcome::Unavailable);
        }
        if receipt.action == CardAction::Watched {
            transaction
                .execute_raw(super::storage::statement(
                    "UPDATE watchlist_items SET is_watched=0 WHERE id=? AND watchlist_id=?",
                    vec![receipt.item_id.into(), receipt.watchlist_id.into()],
                ))
                .await?;
        }
        transaction
            .execute_raw(super::storage::statement(
                "UPDATE watchlists SET last_watched_at=?, updated_at=CURRENT_TIMESTAMP WHERE id=?",
                vec![
                    optional_text(receipt.previous_position),
                    receipt.watchlist_id.into(),
                ],
            ))
            .await?;
        transaction.commit().await?;
        Ok(UndoOutcome::Restored)
    }
}

fn lifecycle_outcome(updated: bool) -> LifecycleOutcome {
    if updated {
        LifecycleOutcome::Updated
    } else {
        LifecycleOutcome::NotFound
    }
}

fn nullable(row: &QueryResult, column: &str) -> Result<Option<String>, DbErr> {
    row.try_get("", column)
}

fn optional_text(value: Option<String>) -> Value {
    value.into()
}
