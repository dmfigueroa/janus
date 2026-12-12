use sea_orm::{
    ConnectionTrait, DbErr,
    sea_query::{Func, Query},
};

use super::WatchlistRecord;
use super::storage::ROTATION_STAMP_FORMAT;

/// Rotation positions after this instant were earned less than a day ago.
/// Read from SQLite so it shares the clock and text format of the stamps.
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
}

impl WatchlistRecord {
    /// The current position when a watch or skip earned it. `None` while the
    /// watchlist still sits where creation or a merge placed it.
    fn last_turn(&self) -> Option<&str> {
        let position = self.last_watched_at.as_deref()?;
        (self.rotation_entry_position.as_deref() != Some(position)).then_some(position)
    }

    pub(crate) fn is_cooling_down(&self, cutoff: &CooldownCutoff) -> bool {
        self.last_turn()
            .is_some_and(|turn| turn > cutoff.0.as_str())
    }
}
