use sea_orm::{
    ColumnTrait, Condition,
    sea_query::{Expr, ExprTrait},
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::WatchlistRecord;
use crate::database::entities::watchlists;

pub(crate) struct CooldownCutoff(String);

impl CooldownCutoff {
    pub(crate) fn current() -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO);
        let cutoff = now.saturating_sub(Duration::from_secs(86_400));
        let secs = i64::try_from(cutoff.as_secs()).unwrap_or(0);
        let millis = cutoff.subsec_millis();
        let timestamp = chrono::DateTime::from_timestamp(secs, millis * 1_000_000)
            .map(|dt| dt.format("%Y-%m-%d %H:%M:%S%.3f").to_string())
            .unwrap_or_default();
        Self(timestamp)
    }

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
