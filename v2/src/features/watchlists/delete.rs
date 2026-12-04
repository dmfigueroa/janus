use super::{Watchlists, storage};
use sea_orm::{ConnectionTrait, DbErr};

/// Outcome of deleting one watchlist row.
///
/// `watchlist_items` and `lineup_watchlists` rows leave with the watchlist through
/// the existing `ON DELETE CASCADE` foreign keys. This operation does not delete them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteOutcome {
    Deleted,
    NotFound,
}

impl Watchlists {
    /// Deletes the watchlist with `watchlist_id`.
    ///
    /// # Errors
    ///
    /// Returns database failures. A missing id is [`DeleteOutcome::NotFound`], not an error.
    pub async fn delete_watchlist(&self, watchlist_id: i64) -> Result<DeleteOutcome, DbErr> {
        let deleted = self
            .0
            .query_one_raw(storage::statement(
                "DELETE FROM watchlists WHERE id=? RETURNING id",
                vec![watchlist_id.into()],
            ))
            .await?;
        Ok(if deleted.is_some() {
            DeleteOutcome::Deleted
        } else {
            DeleteOutcome::NotFound
        })
    }
}
