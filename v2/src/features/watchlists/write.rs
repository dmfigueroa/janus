//! Shared watchlist metadata writes.
//!
//! Web and MCP validate their own transport values, then call these operations.
//! Inserts and updates preserve v1's lifecycle defaults and Drizzle's
//! application-side `updated_at` timestamp, which SeaORM does not emulate.

use super::storage::{NEXT_ROTATION_POSITION, immediate};
use super::{ItemOrderMode, WatchlistRecord, Watchlists};
use sea_orm::{ConnectionTrait, DbErr, TransactionTrait};

/// A validated new watchlist. Omitted optional values keep v1's insert defaults.
#[derive(Debug)]
pub struct NewWatchlist {
    pub name: String,
    pub description: Option<String>,
    pub item_order_mode: Option<ItemOrderMode>,
}

/// A validated partial update. An absent field is unchanged; a present
/// description may be cleared with `None`.
#[derive(Debug)]
pub struct WatchlistChanges {
    pub watchlist_id: i64,
    pub name: Option<String>,
    pub description: Option<Option<String>>,
    pub item_order_mode: Option<ItemOrderMode>,
}

/// Expected domain rejection of an update against current stored state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateOutcome {
    Updated,
    NotFound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetWatched {
    pub item_id: i64,
    pub is_watched: bool,
    pub update_watchlist_recency: bool,
    /// `Some` rejects an item that belongs to a different watchlist.
    pub expect_watchlist_id: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetWatchedOutcome {
    Updated { watchlist_id: i64 },
    Unchanged { watchlist_id: i64 },
    NotFound,
}

impl Watchlists {
    /// Inserts one watchlist with v1 creation defaults and returns its stored row.
    ///
    /// # Errors
    /// Returns database failures, including lock contention and failed commits.
    pub async fn create_watchlist(&self, input: NewWatchlist) -> Result<WatchlistRecord, DbErr> {
        let transaction = self.0.begin().await?;
        let (sql, values) = match input.item_order_mode {
            Some(mode) => (
                format!(
                    "INSERT INTO watchlists (name, description, item_order_mode, updated_at, last_watched_at) \
                     VALUES (?, ?, ?, CURRENT_TIMESTAMP, {NEXT_ROTATION_POSITION}) RETURNING *"
                ),
                vec![
                    input.name.into(),
                    input.description.into(),
                    mode.as_str().into(),
                ],
            ),
            None => (
                format!(
                    "INSERT INTO watchlists (name, description, updated_at, last_watched_at) \
                     VALUES (?, ?, CURRENT_TIMESTAMP, {NEXT_ROTATION_POSITION}) RETURNING *"
                ),
                vec![input.name.into(), input.description.into()],
            ),
        };
        let row = transaction
            .query_one_raw(super::storage::statement(&sql, values))
            .await?
            .ok_or_else(|| DbErr::Custom("Missing created watchlist row".to_owned()))?;
        let record = super::storage::record(&row)?;
        transaction.commit().await?;
        Ok(record)
    }

    /// Applies a partial update inside one transaction.
    ///
    /// # Errors
    /// Returns database failures, including lock contention and failed commits.
    pub async fn update_watchlist(
        &self,
        changes: WatchlistChanges,
    ) -> Result<UpdateOutcome, DbErr> {
        let transaction = self.0.begin_with_options(immediate()).await?;
        if super::storage::item_order_mode(&transaction, changes.watchlist_id)
            .await?
            .is_none()
        {
            return Ok(UpdateOutcome::NotFound);
        }

        if changes.item_order_mode == Some(ItemOrderMode::Custom) {
            transaction
                .execute_raw(super::storage::statement(
                    &format!(
                        "WITH release_order AS (\
                           SELECT id, ROW_NUMBER() OVER (ORDER BY {}) AS rank \
                           FROM watchlist_items WHERE watchlist_id=?\
                         ) \
                         UPDATE watchlist_items \
                         SET custom_rank=(SELECT rank FROM release_order WHERE release_order.id=watchlist_items.id) \
                         WHERE watchlist_id=? \
                           AND NOT EXISTS (SELECT 1 FROM watchlist_items WHERE watchlist_id=? AND custom_rank IS NOT NULL)",
                        ItemOrderMode::Release.order_sql()
                    ),
                    vec![
                        changes.watchlist_id.into(),
                        changes.watchlist_id.into(),
                        changes.watchlist_id.into(),
                    ],
                ))
                .await?;
        }

        let mut assignments = vec!["updated_at=CURRENT_TIMESTAMP"];
        let mut values = Vec::new();
        if let Some(name) = changes.name {
            assignments.push("name=?");
            values.push(name.into());
        }
        if let Some(description) = changes.description {
            assignments.push("description=?");
            values.push(
                description
                    .filter(|description| !description.is_empty())
                    .into(),
            );
        }
        if let Some(mode) = changes.item_order_mode {
            assignments.push("item_order_mode=?");
            values.push(mode.as_str().into());
        }
        values.push(changes.watchlist_id.into());
        transaction
            .execute_raw(super::storage::statement(
                &format!(
                    "UPDATE watchlists SET {} WHERE id=?",
                    assignments.join(", ")
                ),
                values,
            ))
            .await?;
        transaction.commit().await?;
        Ok(UpdateOutcome::Updated)
    }

    /// Sets one item's watched flag to an explicit target.
    ///
    /// A rising unwatched-to-watched edge advances `last_watched_at` when
    /// `update_watchlist_recency` is set. An equal target writes nothing.
    ///
    /// # Errors
    ///
    /// Returns database failures, including lock contention and a rejected recency write.
    pub async fn set_watched(&self, command: SetWatched) -> Result<SetWatchedOutcome, DbErr> {
        let transaction = self.0.begin_with_options(immediate()).await?;
        let Some(row) = transaction
            .query_one_raw(super::storage::statement(
                "SELECT watchlist_id, is_watched FROM watchlist_items WHERE id=?",
                vec![command.item_id.into()],
            ))
            .await?
        else {
            transaction.rollback().await?;
            return Ok(SetWatchedOutcome::NotFound);
        };
        let watchlist_id = row.try_get::<i64>("", "watchlist_id")?;
        if command
            .expect_watchlist_id
            .is_some_and(|expected| expected != watchlist_id)
        {
            transaction.rollback().await?;
            return Ok(SetWatchedOutcome::NotFound);
        }
        let stored_watched = row.try_get::<i64>("", "is_watched")? == 1;
        if stored_watched == command.is_watched {
            transaction.rollback().await?;
            return Ok(SetWatchedOutcome::Unchanged { watchlist_id });
        }
        transaction
            .execute_raw(super::storage::statement(
                "UPDATE watchlist_items SET is_watched=? WHERE id=?",
                vec![i64::from(command.is_watched).into(), command.item_id.into()],
            ))
            .await?;
        if command.is_watched && command.update_watchlist_recency {
            transaction
                .execute_raw(super::storage::statement(
                    &format!(
                        "UPDATE watchlists SET last_watched_at={NEXT_ROTATION_POSITION}, \
                         updated_at=CURRENT_TIMESTAMP WHERE id=?"
                    ),
                    vec![watchlist_id.into()],
                ))
                .await?;
        }
        transaction.commit().await?;
        Ok(SetWatchedOutcome::Updated { watchlist_id })
    }
}
