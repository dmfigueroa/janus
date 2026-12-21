use super::storage::{bump_revision, immediate, next_rotation_position, update_watchlists};
use super::{ItemOrderMode, WatchlistItem, WatchlistRecord, Watchlists};
use crate::database::entities::{watchlist_items, watchlists};
use crate::features::wrapped::events::{
    EventTimestamp, completed_item_count, now_rfc3339, record_item_unwatched, record_item_watched,
    record_watchlist_completed, record_watchlist_paused, record_watchlist_resumed, record_watchlist_skip_undone,
    record_watchlist_skipped, record_watchlist_uncompleted,
};
use sea_orm::{
    ColumnTrait, Condition, DbErr, EntityTrait, QueryFilter, QuerySelect, TransactionTrait,
    sea_query::{Expr, ExprTrait, Func, SimpleExpr},
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(crate) struct CooldownCutoff(String);

impl CooldownCutoff {
    #[cfg(test)]
    pub(crate) fn from_timestamp(timestamp: impl Into<String>) -> Self {
        Self(timestamp.into())
    }

    pub(crate) fn current() -> Self {
        let cutoff = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .saturating_sub(Duration::from_secs(86_400));
        let timestamp = chrono::DateTime::from_timestamp(
            i64::try_from(cutoff.as_secs()).unwrap_or(0),
            cutoff.subsec_millis() * 1_000_000,
        )
        .map(|dt| dt.format("%Y-%m-%d %H:%M:%S%.3f").to_string())
        .unwrap_or_default();
        Self(timestamp)
    }

    pub(crate) fn admits(&self) -> Condition {
        Condition::any()
            .add(watchlists::Column::LastWatchedAt.is_null())
            .add(
                Expr::col((watchlists::Entity, watchlists::Column::RotationEntryPosition))
                    .equals((watchlists::Entity, watchlists::Column::LastWatchedAt)),
            )
            .add(watchlists::Column::LastWatchedAt.lte(self.0.as_str()))
    }
}

impl WatchlistRecord {
    pub(crate) fn is_cooling_down(&self, cutoff: &CooldownCutoff) -> bool {
        self.last_watched_at.as_deref().is_some_and(|position| {
            self.rotation_entry_position.as_deref() != Some(position) && position > cutoff.0.as_str()
        })
    }
}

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
    async fn update_paused(
        &self,
        watchlist_id: i64,
        paused_at: SimpleExpr,
        pausing: bool,
    ) -> Result<LifecycleOutcome, DbErr> {
        let transaction = self.0.begin_with_options(immediate()).await?;
        let Some((watchlist_name, previous_paused)) = watchlists::Entity::find_by_id(watchlist_id)
            .select_only()
            .columns([watchlists::Column::Name, watchlists::Column::PausedAt])
            .into_tuple::<(String, Option<String>)>()
            .one(&transaction)
            .await?
        else {
            return Ok(LifecycleOutcome::NotFound);
        };
        let updated = update_watchlists()
            .col_expr(watchlists::Column::PausedAt, paused_at)
            .filter(watchlists::Column::Id.eq(watchlist_id))
            .exec(&transaction)
            .await?;
        if updated.rows_affected > 0 {
            if pausing && previous_paused.is_none() {
                record_watchlist_paused(&transaction, watchlist_id, &watchlist_name).await?;
            } else if !pausing && previous_paused.is_some() {
                record_watchlist_resumed(&transaction, watchlist_id, &watchlist_name).await?;
            }
            bump_revision(&transaction, watchlist_id).await?;
        }
        transaction.commit().await?;
        Ok(if updated.rows_affected > 0 { LifecycleOutcome::Updated } else { LifecycleOutcome::NotFound })
    }

    pub async fn pause_watchlist(&self, watchlist_id: i64) -> Result<LifecycleOutcome, DbErr> {
        self.update_paused(
            watchlist_id,
            Func::coalesce([Expr::col(watchlists::Column::PausedAt), Expr::current_timestamp()]).into(),
            true,
        )
        .await
    }

    pub async fn resume_watchlist(&self, watchlist_id: i64) -> Result<LifecycleOutcome, DbErr> {
        self.update_paused(watchlist_id, Expr::val(Option::<String>::None), false).await
    }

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

    pub async fn rotate_card(&self, command: RotateCard) -> Result<RotateOutcome, DbErr> {
        use watchlists::Column;
        let transaction = self.0.begin_with_options(immediate()).await?;
        let Some((paused_at, previous_position, mode)) = watchlists::Entity::find_by_id(command.watchlist_id)
            .select_only()
            .columns([Column::PausedAt, Column::LastWatchedAt, Column::ItemOrderMode])
            .into_tuple::<(Option<String>, Option<String>, ItemOrderMode)>()
            .one(&transaction)
            .await?
        else {
            return Ok(RotateOutcome::Inactive);
        };
        if paused_at.is_some() {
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
            return Ok(RotateOutcome::Stale);
        };
        if command.action == CardAction::Watched {
            set_item_watched(&transaction, command.watchlist_id, command.item_id, true).await?;
        }
        let updated = update_watchlists()
            .col_expr(Column::LastWatchedAt, next_rotation_position())
            .filter(Column::Id.eq(command.watchlist_id))
            .exec_with_returning(&transaction)
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| DbErr::Custom("Rotation update returned no watchlist".to_owned()))?;
        let applied_position =
            updated.last_watched_at.ok_or_else(|| DbErr::Custom("Rotation update returned no position".to_owned()))?;
        match command.action {
            CardAction::Watched => {
                let occurred = now_rfc3339();
                record_item_watched(&transaction, &updated.name, &item, EventTimestamp::At(occurred.clone())).await?;
                if let Some(total_items) = completed_item_count(&transaction, command.watchlist_id).await? {
                    record_watchlist_completed(
                        &transaction,
                        command.watchlist_id,
                        &updated.name,
                        total_items,
                        Some(occurred),
                    )
                    .await?;
                }
            }
            CardAction::Skip => {
                record_watchlist_skipped(&transaction, command.watchlist_id, &updated.name, Some(&item)).await?;
            }
        }
        bump_revision(&transaction, command.watchlist_id).await?;
        transaction.commit().await?;
        Ok(RotateOutcome::Applied(RotatedCard {
            receipt: CardReceipt {
                watchlist_id: command.watchlist_id,
                item_id: command.item_id,
                action: command.action,
                previous_position,
                applied_position,
            },
            item: Box::new(item),
            watchlist_name: updated.name,
        }))
    }

    pub async fn undo_card(&self, receipt: CardReceipt) -> Result<UndoOutcome, DbErr> {
        let transaction = self.0.begin_with_options(immediate()).await?;
        let Some((watchlist_name, last_watched_at)) = watchlists::Entity::find_by_id(receipt.watchlist_id)
            .select_only()
            .columns([watchlists::Column::Name, watchlists::Column::LastWatchedAt])
            .into_tuple::<(String, Option<String>)>()
            .one(&transaction)
            .await?
        else {
            return Ok(UndoOutcome::Unavailable);
        };
        let Some(item) = watchlist_items::Entity::find_by_id(receipt.item_id)
            .filter(watchlist_items::Column::WatchlistId.eq(receipt.watchlist_id))
            .one(&transaction)
            .await?
        else {
            return Ok(UndoOutcome::Unavailable);
        };
        if last_watched_at.as_deref() != Some(receipt.applied_position.as_str())
            || (receipt.action == CardAction::Watched && !item.is_watched)
        {
            return Ok(UndoOutcome::Unavailable);
        }
        match receipt.action {
            CardAction::Watched => {
                let previously_completed = completed_item_count(&transaction, receipt.watchlist_id).await?;
                set_item_watched(&transaction, receipt.watchlist_id, receipt.item_id, false).await?;
                record_item_unwatched(&transaction, &watchlist_name, &item).await?;
                if let Some(total_items) = previously_completed {
                    record_watchlist_uncompleted(&transaction, receipt.watchlist_id, &watchlist_name, total_items)
                        .await?;
                }
            }
            CardAction::Skip => {
                record_watchlist_skip_undone(&transaction, receipt.watchlist_id, &watchlist_name, Some(&item)).await?;
            }
        }
        update_watchlists()
            .col_expr(watchlists::Column::LastWatchedAt, Expr::val(receipt.previous_position))
            .filter(watchlists::Column::Id.eq(receipt.watchlist_id))
            .exec(&transaction)
            .await?;
        bump_revision(&transaction, receipt.watchlist_id).await?;
        transaction.commit().await?;
        Ok(UndoOutcome::Restored)
    }
}

async fn set_item_watched(
    transaction: &impl sea_orm::ConnectionTrait,

    watchlist_id: i64,

    item_id: i64,

    is_watched: bool,
) -> Result<(), DbErr> {
    use watchlist_items::Column;
    watchlist_items::Entity::update_many()
        .col_expr(Column::IsWatched, Expr::val(is_watched))
        .filter(Column::Id.eq(item_id))
        .filter(Column::WatchlistId.eq(watchlist_id))
        .exec(transaction)
        .await?;
    Ok(())
}

pub(crate) async fn skip_watchlist_in<C: sea_orm::ConnectionTrait>(
    transaction: &C,

    watchlist_id: i64,
) -> Result<SkipOutcome, DbErr> {
    use watchlists::Column;
    let Some((watchlist_name, paused_at, mode)) = watchlists::Entity::find_by_id(watchlist_id)
        .select_only()
        .columns([Column::Name, Column::PausedAt, Column::ItemOrderMode])
        .into_tuple::<(String, Option<String>, ItemOrderMode)>()
        .one(transaction)
        .await?
    else {
        return Ok(SkipOutcome::NotFound);
    };
    if paused_at.is_some() {
        return Ok(SkipOutcome::Paused);
    }
    let next_item = mode
        .apply_order(
            watchlist_items::Entity::find()
                .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
                .filter(watchlist_items::Column::IsWatched.eq(false)),
        )
        .one(transaction)
        .await?;
    update_watchlists()
        .col_expr(Column::LastWatchedAt, next_rotation_position())
        .filter(Column::Id.eq(watchlist_id))
        .filter(Column::PausedAt.is_null())
        .exec(transaction)
        .await?;
    record_watchlist_skipped(transaction, watchlist_id, &watchlist_name, next_item.as_ref()).await?;
    Ok(SkipOutcome::Skipped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::watchlists::test_record;
    use proptest::prelude::*;

    fn record_with_positions(
        last_watched_at: Option<String>,

        rotation_entry_position: Option<String>,
    ) -> WatchlistRecord {
        WatchlistRecord { last_watched_at, rotation_entry_position, ..test_record(1, "Test") }
    }

    fn timestamp_strategy() -> impl Strategy<Value = String> {
        (0_u32..=23, 0_u32..=59, 0_u32..=59, 0_u32..=999)
            .prop_map(|(hour, minute, sec, millis)| format!("2026-06-15 {hour:02}:{minute:02}:{sec:02}.{millis:03}"))
    }

    #[test]
    fn cooldown_edge_cases() {
        let cutoff = CooldownCutoff::from_timestamp("2026-06-15 12:00:00.000");
        assert!(!record_with_positions(None, Some("2026-06-15 13:00:00.000".into())).is_cooling_down(&cutoff));
        assert!(!record_with_positions(Some("2026-06-15 12:00:00.000".into()), None).is_cooling_down(&cutoff));
        assert!(
            !record_with_positions(Some("2026-06-15 12:05:00.000".into()), Some("2026-06-15 12:05:00.000".into()))
                .is_cooling_down(&cutoff)
        );
    }

    proptest! {
        #[test]
        fn matching_rotation_entry_position_is_never_cooling_down(position in timestamp_strategy(), cutoff in timestamp_strategy()) {
            prop_assert!(!record_with_positions(Some(position.clone()), Some(position)).is_cooling_down(&CooldownCutoff::from_timestamp(cutoff)));
        }
        #[test]
        fn non_entry_turn_cools_down_iff_strictly_after_cutoff(
            position in timestamp_strategy(), entry in prop::option::of(timestamp_strategy()), cutoff in timestamp_strategy(),
        ) {
            let expected = entry.as_deref() != Some(position.as_str()) && position > cutoff;
            prop_assert_eq!(record_with_positions(Some(position), entry).is_cooling_down(&CooldownCutoff::from_timestamp(cutoff)), expected);
        }
        #[test]
        fn advancing_cutoff_forward_monotonically_admits_watchlists(
            position in prop::option::of(timestamp_strategy()), entry in prop::option::of(timestamp_strategy()),
            earlier in timestamp_strategy(), later in timestamp_strategy(),
        ) {
            let (first, second) = if earlier <= later { (earlier, later) } else { (later, earlier) };
            let record = record_with_positions(position, entry);
            if !record.is_cooling_down(&CooldownCutoff::from_timestamp(first)) {
                prop_assert!(!record.is_cooling_down(&CooldownCutoff::from_timestamp(second)));
            }
        }
    }
}
