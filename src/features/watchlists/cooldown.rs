use sea_orm::{
    ColumnTrait, Condition,
    sea_query::{Expr, ExprTrait},
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::WatchlistRecord;
use crate::database::entities::watchlists;

pub(crate) struct CooldownCutoff(String);

impl CooldownCutoff {
    #[cfg(test)]
    pub(crate) fn from_timestamp(timestamp: impl Into<String>) -> Self {
        Self(timestamp.into())
    }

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::watchlists::ItemOrderMode;
    use proptest::prelude::*;

    fn record_with_positions(
        last_watched_at: Option<String>,
        rotation_entry_position: Option<String>,
    ) -> WatchlistRecord {
        WatchlistRecord {
            id: 1,
            name: "Test".into(),
            description: None,
            created_at: "2024-01-01 00:00:00".into(),
            updated_at: None,
            last_watched_at,
            rotation_entry_position,
            last_item_added_at: None,
            item_order_mode: ItemOrderMode::Release,
            paused_at: None,
        }
    }

    fn timestamp_strategy() -> impl Strategy<Value = String> {
        (0_u32..=23, 0_u32..=59, 0_u32..=59, 0_u32..=999).prop_map(|(hour, minute, sec, millis)| {
            format!("2026-06-15 {hour:02}:{minute:02}:{sec:02}.{millis:03}")
        })
    }

    #[test]
    fn watchlist_with_no_last_watched_at_never_cools_down() {
        let cutoff = CooldownCutoff::from_timestamp("2026-06-15 12:00:00.000");
        let record = record_with_positions(None, Some("2026-06-15 13:00:00.000".into()));
        assert!(!record.is_cooling_down(&cutoff));
    }

    #[test]
    fn watchlist_at_exact_cutoff_boundary_is_admitted() {
        let stamp = "2026-06-15 12:00:00.000";
        let cutoff = CooldownCutoff::from_timestamp(stamp);
        let record = record_with_positions(Some(stamp.into()), None);
        assert!(!record.is_cooling_down(&cutoff));
    }

    #[test]
    fn newly_created_entry_position_bypasses_cooldown_until_first_turn() {
        let cutoff = CooldownCutoff::from_timestamp("2026-06-15 12:00:00.000");
        let fresh = "2026-06-15 12:05:00.000";
        let record = record_with_positions(Some(fresh.into()), Some(fresh.into()));
        assert!(!record.is_cooling_down(&cutoff));
    }

    proptest! {
        #[test]
        fn matching_rotation_entry_position_is_never_cooling_down(
            position in timestamp_strategy(),
            cutoff in timestamp_strategy(),
        ) {
            let record = record_with_positions(Some(position.clone()), Some(position));
            prop_assert!(!record.is_cooling_down(&CooldownCutoff::from_timestamp(cutoff)));
        }

        #[test]
        fn non_entry_turn_cools_down_iff_strictly_after_cutoff(
            position in timestamp_strategy(),
            entry in prop::option::of(timestamp_strategy()),
            cutoff in timestamp_strategy(),
        ) {
            let record = record_with_positions(Some(position.clone()), entry.clone());
            let expected = entry.as_deref() != Some(position.as_str()) && position > cutoff;
            prop_assert_eq!(record.is_cooling_down(&CooldownCutoff::from_timestamp(cutoff)), expected);
        }

        #[test]
        fn advancing_cutoff_forward_monotonically_admits_watchlists(
            position in prop::option::of(timestamp_strategy()),
            entry in prop::option::of(timestamp_strategy()),
            earlier in timestamp_strategy(),
            later in timestamp_strategy(),
        ) {
            let (first, second) = if earlier <= later {
                (earlier, later)
            } else {
                (later, earlier)
            };
            let record = record_with_positions(position, entry);
            if !record.is_cooling_down(&CooldownCutoff::from_timestamp(first)) {
                prop_assert!(!record.is_cooling_down(&CooldownCutoff::from_timestamp(second)));
            }
        }
    }
}
