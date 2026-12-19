use super::storage::{bump_revision, immediate, next_rotation_position, update_watchlists};
use super::{ItemOrderMode, WatchlistItem, Watchlists};
use crate::database::entities::{watchlist_items, watchlists};
use sea_orm::{
    ColumnTrait, DbErr, EntityTrait, QueryFilter, QuerySelect, TransactionTrait,
    sea_query::{Expr, Func},
};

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

#[derive(Clone, Debug, PartialEq)]
pub struct RotatedCard {
    pub receipt: CardReceipt,
    pub item: Box<WatchlistItem>,
    pub watchlist_name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RotateOutcome {
    Applied(RotatedCard),
    Inactive,
    Stale,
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
        let transaction = self.0.begin_with_options(immediate()).await?;
        let paused_at = Func::coalesce([
            Expr::col(watchlists::Column::PausedAt),
            Expr::current_timestamp(),
        ]);
        let updated = update_watchlists()
            .col_expr(watchlists::Column::PausedAt, paused_at.into())
            .filter(watchlists::Column::Id.eq(watchlist_id))
            .exec(&transaction)
            .await?;
        if updated.rows_affected > 0 {
            bump_revision(&transaction, watchlist_id).await?;
        }
        transaction.commit().await?;
        Ok(lifecycle_outcome(updated.rows_affected > 0))
    }

    /// Clears `paused_at` and leaves `last_watched_at` where it is.
    ///
    /// # Errors
    ///
    /// Returns database failures.
    pub async fn resume_watchlist(&self, watchlist_id: i64) -> Result<LifecycleOutcome, DbErr> {
        let transaction = self.0.begin_with_options(immediate()).await?;
        let updated = update_watchlists()
            .col_expr(
                watchlists::Column::PausedAt,
                Expr::val(Option::<String>::None),
            )
            .filter(watchlists::Column::Id.eq(watchlist_id))
            .exec(&transaction)
            .await?;
        if updated.rows_affected > 0 {
            bump_revision(&transaction, watchlist_id).await?;
        }
        transaction.commit().await?;
        Ok(lifecycle_outcome(updated.rows_affected > 0))
    }

    /// Moves an unpaused watchlist to the back of the rotation. Items stay unwatched.
    ///
    /// # Errors
    ///
    /// Returns database failures, including a rejected recency write.
    pub async fn skip_watchlist(&self, watchlist_id: i64) -> Result<SkipOutcome, DbErr> {
        let transaction = self.0.begin_with_options(immediate()).await?;
        let outcome = skip_watchlist_in(&transaction, watchlist_id).await?;
        if outcome == SkipOutcome::Skipped {
            bump_revision(&transaction, watchlist_id).await?;
            transaction.commit().await?;
        } else {
            transaction.rollback().await?;
        }
        Ok(outcome)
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
        let Some((paused_at, previous_position, mode)) =
            watchlists::Entity::find_by_id(command.watchlist_id)
                .select_only()
                .columns([
                    watchlists::Column::PausedAt,
                    watchlists::Column::LastWatchedAt,
                    watchlists::Column::ItemOrderMode,
                ])
                .into_tuple::<(Option<String>, Option<String>, ItemOrderMode)>()
                .one(&transaction)
                .await?
        else {
            transaction.rollback().await?;
            return Ok(RotateOutcome::Inactive);
        };
        if paused_at.is_some() {
            transaction.rollback().await?;
            return Ok(RotateOutcome::Inactive);
        }
        let next = mode
            .apply_order(
                watchlist_items::Entity::find()
                    .filter(watchlist_items::Column::WatchlistId.eq(command.watchlist_id))
                    .filter(watchlist_items::Column::IsWatched.eq(false)),
            )
            .one(&transaction)
            .await?;
        let Some(item) = next.filter(|item| item.id == command.item_id) else {
            transaction.rollback().await?;
            return Ok(RotateOutcome::Stale);
        };
        if command.action == CardAction::Watched {
            watchlist_items::Entity::update_many()
                .col_expr(watchlist_items::Column::IsWatched, Expr::val(true))
                .filter(watchlist_items::Column::Id.eq(command.item_id))
                .filter(watchlist_items::Column::WatchlistId.eq(command.watchlist_id))
                .exec(&transaction)
                .await?;
        }
        let updated = update_watchlists()
            .col_expr(watchlists::Column::LastWatchedAt, next_rotation_position())
            .filter(watchlists::Column::Id.eq(command.watchlist_id))
            .exec_with_returning(&transaction)
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| DbErr::Custom("Rotation update returned no watchlist".to_owned()))?;
        let applied_position = updated
            .last_watched_at
            .ok_or_else(|| DbErr::Custom("Rotation update returned no position".to_owned()))?;
        let receipt = CardReceipt {
            watchlist_id: command.watchlist_id,
            item_id: command.item_id,
            action: command.action,
            previous_position,
            applied_position,
        };
        bump_revision(&transaction, command.watchlist_id).await?;
        transaction.commit().await?;
        Ok(RotateOutcome::Applied(RotatedCard {
            receipt,
            item: Box::new(item),
            watchlist_name: updated.name,
        }))
    }

    /// Restores the item and rotation position from a card receipt when nothing newer landed.
    ///
    /// # Errors
    ///
    /// Returns database failures.
    pub async fn undo_card(&self, receipt: CardReceipt) -> Result<UndoOutcome, DbErr> {
        let transaction = self.0.begin_with_options(immediate()).await?;
        let Some(last_watched_at) = watchlists::Entity::find_by_id(receipt.watchlist_id)
            .select_only()
            .column(watchlists::Column::LastWatchedAt)
            .into_tuple::<Option<String>>()
            .one(&transaction)
            .await?
        else {
            transaction.rollback().await?;
            return Ok(UndoOutcome::Unavailable);
        };
        let Some(is_watched) = watchlist_items::Entity::find_by_id(receipt.item_id)
            .filter(watchlist_items::Column::WatchlistId.eq(receipt.watchlist_id))
            .select_only()
            .column(watchlist_items::Column::IsWatched)
            .into_tuple::<bool>()
            .one(&transaction)
            .await?
        else {
            transaction.rollback().await?;
            return Ok(UndoOutcome::Unavailable);
        };
        let position_matches =
            last_watched_at.as_deref() == Some(receipt.applied_position.as_str());
        let item_matches = receipt.action == CardAction::Skip || is_watched;
        if !position_matches || !item_matches {
            transaction.rollback().await?;
            return Ok(UndoOutcome::Unavailable);
        }
        if receipt.action == CardAction::Watched {
            watchlist_items::Entity::update_many()
                .col_expr(watchlist_items::Column::IsWatched, Expr::val(false))
                .filter(watchlist_items::Column::Id.eq(receipt.item_id))
                .filter(watchlist_items::Column::WatchlistId.eq(receipt.watchlist_id))
                .exec(&transaction)
                .await?;
        }
        update_watchlists()
            .col_expr(
                watchlists::Column::LastWatchedAt,
                Expr::val(receipt.previous_position),
            )
            .filter(watchlists::Column::Id.eq(receipt.watchlist_id))
            .exec(&transaction)
            .await?;
        bump_revision(&transaction, receipt.watchlist_id).await?;
        transaction.commit().await?;
        Ok(UndoOutcome::Restored)
    }
}

pub(crate) async fn skip_watchlist_in<C: sea_orm::ConnectionTrait>(
    transaction: &C,
    watchlist_id: i64,
) -> Result<SkipOutcome, DbErr> {
    let Some(paused_at) = watchlists::Entity::find_by_id(watchlist_id)
        .select_only()
        .column(watchlists::Column::PausedAt)
        .into_tuple::<Option<String>>()
        .one(transaction)
        .await?
    else {
        return Ok(SkipOutcome::NotFound);
    };
    if paused_at.is_some() {
        return Ok(SkipOutcome::Paused);
    }
    update_watchlists()
        .col_expr(watchlists::Column::LastWatchedAt, next_rotation_position())
        .filter(watchlists::Column::Id.eq(watchlist_id))
        .filter(watchlists::Column::PausedAt.is_null())
        .exec(transaction)
        .await?;
    Ok(SkipOutcome::Skipped)
}

fn lifecycle_outcome(updated: bool) -> LifecycleOutcome {
    if updated {
        LifecycleOutcome::Updated
    } else {
        LifecycleOutcome::NotFound
    }
}
