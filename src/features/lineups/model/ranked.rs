use super::{CustomLineup, Lineup, SystemLineup, SystemLineupKey};
use crate::features::lineups::storage::StoredLineup;
use crate::features::watchlists::{CooldownCutoff, WatchlistRank, WatchlistSummary};
use std::collections::{HashMap, HashSet};

pub struct RankedLineup {
    entry: StoredLineup,
    pub configured: Vec<i64>,
    pub eligible: Vec<i64>,
}

impl RankedLineup {
    pub fn build(
        entry: StoredLineup,
        ranks: &[WatchlistRank],
        memberships: &HashMap<i64, HashSet<i64>>,
        cutoff: &CooldownCutoff,
    ) -> Self {
        let rotating = ranks.iter().filter(|rank| {
            rank.next_media_type.is_some()
                && !rank.watchlist.is_paused()
                && !rank.watchlist.is_cooling_down(cutoff)
        });
        let (configured, eligible) = match &entry {
            StoredLineup::System { system_key, .. } => {
                let eligible = rotating
                    .filter(|rank| {
                        rank.next_media_type.is_some_and(|media_type| {
                            SystemLineupKey::for_media_type(media_type) == *system_key
                        })
                    })
                    .map(|rank| rank.watchlist.id)
                    .collect();
                (Vec::new(), eligible)
            }
            StoredLineup::Custom { identity } => {
                let members = memberships.get(&identity.id);
                let is_member = |rank: &&WatchlistRank| {
                    members.is_some_and(|members| members.contains(&rank.watchlist.id))
                };
                let configured = ranks
                    .iter()
                    .filter(is_member)
                    .map(|rank| rank.watchlist.id)
                    .collect();
                let eligible = rotating
                    .filter(is_member)
                    .map(|rank| rank.watchlist.id)
                    .collect();
                (configured, eligible)
            }
        };
        Self {
            entry,
            configured,
            eligible,
        }
    }

    pub fn into_lineup(self, summaries: &HashMap<i64, &WatchlistSummary>) -> Lineup {
        let eligible_watchlists = pick(&self.eligible, summaries);
        match self.entry {
            StoredLineup::System {
                identity,
                system_key,
            } => Lineup::System(SystemLineup {
                identity,
                system_key,
                eligible_watchlists,
            }),
            StoredLineup::Custom { identity } => Lineup::Custom(CustomLineup {
                identity,
                configured_watchlists: pick(&self.configured, summaries),
                eligible_watchlists,
            }),
        }
    }
}

fn pick(ids: &[i64], summaries: &HashMap<i64, &WatchlistSummary>) -> Vec<WatchlistSummary> {
    ids.iter()
        .filter_map(|id| summaries.get(id).map(|summary| (*summary).clone()))
        .collect()
}
