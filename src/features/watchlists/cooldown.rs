use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DbErr,
    sea_query::{Expr, ExprTrait, Func, Query},
};

use super::WatchlistRecord;
use super::storage::ROTATION_STAMP_FORMAT;
use crate::database::entities::watchlists;

pub(crate) struct CooldownCutoff(String);

impl CooldownCutoff {
    pub(crate) async fn read<C: ConnectionTrait>(database: &C) -> Result<Self, DbErr> {
        let select = Query::select()
            .expr(
                Func::cust("strftime")
                    .arg(ROTATION_STAMP_FORMAT)
                    .arg("now")
                    .arg("-1 day"),
            )
            .to_owned();
        let row = database
            .query_one(&select)
            .await?
            .ok_or_else(|| DbErr::Custom("Missing cool-down cutoff".to_owned()))?;
        row.try_get_by_index(0).map(Self)
    }

    /// Matches `watchlists` rows that are not cooling down; must stay the
    /// negation of [`WatchlistRecord::is_cooling_down`].
    pub(crate) fn admits(&self) -> Condition {
        Condition::any()
            .add(watchlists::Column::LastWatchedAt.is_null())
            .add(
                Expr::col((
                    watchlists::Entity,
                    watchlists::Column::RotationEntryPosition,
                ))
                .equals((watchlists::Entity, watchlists::Column::LastWatchedAt)),
            )
            .add(watchlists::Column::LastWatchedAt.lte(self.0.as_str()))
    }
}

impl WatchlistRecord {
    pub(crate) fn is_cooling_down(&self, cutoff: &CooldownCutoff) -> bool {
        self.last_watched_at.as_deref().is_some_and(|position| {
            self.rotation_entry_position.as_deref() != Some(position)
                && position > cutoff.0.as_str()
        })
    }
}
