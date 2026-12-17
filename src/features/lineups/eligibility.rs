use super::SystemLineupKey;
use super::storage::StoredLineup;
use crate::features::watchlists::MediaType;
use std::collections::{HashMap, HashSet};

pub(super) fn accepts(
    entry: &StoredLineup,
    watchlist_id: i64,
    next_media_type: MediaType,
    memberships: &HashMap<i64, HashSet<i64>>,
) -> bool {
    match entry {
        StoredLineup::System { system_key, .. } => {
            SystemLineupKey::for_media_type(next_media_type) == *system_key
        }
        StoredLineup::Custom { identity } => memberships
            .get(&identity.id)
            .is_some_and(|members| members.contains(&watchlist_id)),
    }
}

pub(super) fn accepts_system_summary(system_key: SystemLineupKey, media_type: MediaType) -> bool {
    SystemLineupKey::for_media_type(media_type) == system_key
}
