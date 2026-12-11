use super::Watchlists;
use crate::database::entities::watchlists;
use sea_orm::{DbErr, EntityTrait};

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
        let deleted = watchlists::Entity::delete_by_id(watchlist_id)
            .exec(&self.0)
            .await?;
        Ok(if deleted.rows_affected > 0 {
            DeleteOutcome::Deleted
        } else {
            DeleteOutcome::NotFound
        })
    }
}
