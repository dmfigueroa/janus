use super::{CustomLineup, Lineup, LineupOverview, SystemLineup, SystemLineupKey};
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
        let rotating = rotating_ranks(ranks, cutoff);
        let (configured, eligible) = match &entry {
            StoredLineup::System { system_key, .. } => {
                (Vec::new(), eligible_for_system(*system_key, &rotating))
            }
            StoredLineup::Custom { identity } => {
                ids_for_custom(identity.id, ranks, &rotating, memberships)
            }
        };
        Self {
            entry,
            configured,
            eligible,
        }
    }

    pub fn into_lineup(self, summaries: &HashMap<i64, &WatchlistSummary>) -> Lineup {
        let eligible_watchlists = summaries_for(&self.eligible, summaries);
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
                configured_watchlists: summaries_for(&self.configured, summaries),
                eligible_watchlists,
            }),
        }
    }

    pub fn into_overview(self) -> LineupOverview {
        match self.entry {
            StoredLineup::System {
                identity,
                system_key,
            } => LineupOverview::System {
                identity,
                system_key,
            },
            StoredLineup::Custom { identity } => LineupOverview::Custom {
                configured_count: self.configured.len(),
                eligible_count: self.eligible.len(),
                identity,
            },
        }
    }
}

fn is_rotating(rank: &WatchlistRank, cutoff: &CooldownCutoff) -> bool {
    rank.next_media_type.is_some()
        && !rank.watchlist.is_paused()
        && !rank.watchlist.is_cooling_down(cutoff)
}

fn rotating_ranks<'a>(
    ranks: &'a [WatchlistRank],
    cutoff: &CooldownCutoff,
) -> Vec<&'a WatchlistRank> {
    ranks
        .iter()
        .filter(|rank| is_rotating(rank, cutoff))
        .collect()
}

fn eligible_for_system(system_key: SystemLineupKey, rotating: &[&WatchlistRank]) -> Vec<i64> {
    rotating
        .iter()
        .filter(|rank| {
            rank.next_media_type
                .is_some_and(|media_type| SystemLineupKey::for_media_type(media_type) == system_key)
        })
        .map(|rank| rank.watchlist.id)
        .collect()
}

fn ids_for_custom(
    lineup_id: i64,
    ranks: &[WatchlistRank],
    rotating: &[&WatchlistRank],
    memberships: &HashMap<i64, HashSet<i64>>,
) -> (Vec<i64>, Vec<i64>) {
    let members = memberships.get(&lineup_id);
    (
        member_ids(ranks.iter(), members),
        member_ids(rotating.iter().copied(), members),
    )
}

fn member_ids<'a>(
    ranks: impl IntoIterator<Item = &'a WatchlistRank>,
    members: Option<&HashSet<i64>>,
) -> Vec<i64> {
    ranks
        .into_iter()
        .filter(|rank| members.is_some_and(|members| members.contains(&rank.watchlist.id)))
        .map(|rank| rank.watchlist.id)
        .collect()
}

fn summaries_for(
    ids: &[i64],
    summaries: &HashMap<i64, &WatchlistSummary>,
) -> Vec<WatchlistSummary> {
    ids.iter()
        .filter_map(|id| summaries.get(id).map(|summary| (*summary).clone()))
        .collect()
}
