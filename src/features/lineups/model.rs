use super::{StoredLineup, begin_seeded_read};
pub use crate::database::entities::system_lineup_key::SystemLineupKey;
use crate::database::entities::{lineup_watchlists, lineups, watchlists};
use crate::features::watchlists::*;
use sea_orm::{ConnectionTrait, DbErr, sea_query::*};
use std::{
    collections::{HashMap, HashSet},
    fmt,
    str::FromStr,
};

pub(crate) const FEATURED_LIMIT: usize = 3;
pub(crate) const UPCOMING_LIMIT: usize = 6;

pub(crate) fn watch_now_key(reference: LineupReference) -> String {
    match reference {
        LineupReference::System(key) => format!("system-{}", key.as_str()),
        LineupReference::Custom(id) => format!("custom-{id}"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineupReference {
    System(SystemLineupKey),
    Custom(i64),
}

impl fmt::Display for LineupReference {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::System(key) => write!(formatter, "system:{}", key.as_str()),
            Self::Custom(id) => write!(formatter, "custom:{id}"),
        }
    }
}

impl FromStr for LineupReference {
    type Err = &'static str;

    fn from_str(token: &str) -> Result<Self, Self::Err> {
        let trimmed = token.trim();
        if let Some(key) = trimmed.strip_prefix("system:") {
            return SystemLineupKey::parse(key).map(Self::System).ok_or("Invalid lineup reference.");
        }
        trimmed
            .strip_prefix("custom:")
            .filter(|raw| raw.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|raw| raw.parse::<i64>().ok())
            .filter(|&id| id > 0)
            .map(Self::Custom)
            .ok_or("Invalid lineup reference.")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SystemLineup {
    pub identity: lineups::Model,
    pub system_key: SystemLineupKey,
    pub eligible_watchlists: Vec<WatchlistSummary>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CustomLineup {
    pub identity: lineups::Model,
    pub configured_watchlists: Vec<WatchlistSummary>,
    pub eligible_watchlists: Vec<WatchlistSummary>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lineup {
    System(SystemLineup),
    Custom(CustomLineup),
}

impl Lineup {
    pub fn identity(&self) -> &lineups::Model {
        match self {
            Self::System(lineup) => &lineup.identity,
            Self::Custom(lineup) => &lineup.identity,
        }
    }

    pub fn reference(&self) -> LineupReference {
        match self {
            Self::System(lineup) => LineupReference::System(lineup.system_key),
            Self::Custom(lineup) => LineupReference::Custom(lineup.identity.id),
        }
    }

    pub fn eligible_watchlists(&self) -> &[WatchlistSummary] {
        match self {
            Self::System(lineup) => &lineup.eligible_watchlists,
            Self::Custom(lineup) => &lineup.eligible_watchlists,
        }
    }

    pub fn is_visible_on_watch_now(&self) -> bool {
        self.identity().enabled && !self.eligible_watchlists().is_empty()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LineupManagementData {
    pub lineups: Vec<Lineup>,
    pub watchlists: Vec<WatchlistSummary>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineupOverview {
    System { identity: lineups::Model, system_key: SystemLineupKey },
    Custom { identity: lineups::Model, configured_count: usize, eligible_count: usize },
}

impl LineupOverview {
    pub fn identity(&self) -> &lineups::Model {
        match self {
            Self::System { identity, .. } | Self::Custom { identity, .. } => identity,
        }
    }

    pub fn reference(&self) -> LineupReference {
        match self {
            Self::System { system_key, .. } => LineupReference::System(*system_key),
            Self::Custom { identity, .. } => LineupReference::Custom(identity.id),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum WatchNow {
    Empty,
    Stage(StagedLineup),
    Picker(Vec<LineupPreview>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct StagedLineup {
    pub identity: lineups::Model,
    pub reference: LineupReference,
    pub next_up: Vec<WatchlistSummary>,
    pub has_more: bool,
    pub other_lineups_visible: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LineupPreview {
    pub identity: lineups::Model,
    pub reference: LineupReference,
    pub eligible_count: usize,
    pub next_up: Vec<WatchlistSummary>,
}

#[derive(Default, Debug)]
struct RotationQueue {
    eligible_count: usize,
    watchlist_ids: Vec<i64>,
}

fn system_media_types(system_key: SystemLineupKey) -> Vec<&'static str> {
    MediaType::ALL
        .into_iter()
        .filter(|&media_type| SystemLineupKey::for_media_type(media_type) == system_key)
        .map(MediaType::as_str)
        .collect()
}

fn eligible_watchlists_query(cutoff: &CooldownCutoff) -> SelectStatement {
    use crate::database::entities::watchlist_stats;
    Query::select()
        .column((watchlists::Entity, watchlists::Column::Id))
        .from(watchlists::Entity)
        .inner_join(
            watchlist_stats::Entity,
            Expr::col((watchlist_stats::Entity, watchlist_stats::Column::WatchlistId))
                .equals((watchlists::Entity, watchlists::Column::Id)),
        )
        .and_where(Expr::col((watchlists::Entity, watchlists::Column::PausedAt)).is_null())
        .and_where(Expr::col((watchlist_stats::Entity, watchlist_stats::Column::NextMediaType)).is_not_null())
        .cond_where(cutoff.admits())
        .to_owned()
}

async fn load_single_lineup_ids<C: ConnectionTrait>(
    database: &C,
    entry: &StoredLineup,
    cutoff: &CooldownCutoff,
    limit: usize,
) -> Result<Vec<i64>, DbErr> {
    use crate::database::entities::watchlist_stats;
    let mut query = eligible_watchlists_query(cutoff);
    match entry {
        StoredLineup::System { system_key, .. } => {
            query.and_where(
                Expr::col((watchlist_stats::Entity, watchlist_stats::Column::NextMediaType))
                    .is_in(system_media_types(*system_key)),
            );
        }
        StoredLineup::Custom { identity } => {
            query
                .inner_join(
                    lineup_watchlists::Entity,
                    Expr::col((lineup_watchlists::Entity, lineup_watchlists::Column::WatchlistId))
                        .equals((watchlists::Entity, watchlists::Column::Id)),
                )
                .and_where(Expr::col((lineup_watchlists::Entity, lineup_watchlists::Column::LineupId)).eq(identity.id));
        }
    }
    query
        .order_by((watchlists::Entity, watchlists::Column::LastWatchedAt), Order::Asc)
        .order_by((watchlists::Entity, watchlists::Column::CreatedAt), Order::Asc)
        .order_by((watchlists::Entity, watchlists::Column::Id), Order::Asc)
        .limit(limit as u64);
    database.query_all(&query).await?.into_iter().map(|row| row.try_get_by_index::<i64>(0)).collect()
}

async fn has_other_visible_lineup<C: ConnectionTrait>(
    database: &C,
    enabled: &[StoredLineup],
    selected_index: usize,
    cutoff: &CooldownCutoff,
) -> Result<bool, DbErr> {
    use crate::database::entities::watchlist_stats;
    if enabled.len() <= 1 {
        return Ok(false);
    }
    let mut other_media = Vec::new();
    let mut other_custom_ids = Vec::new();
    for (index, entry) in enabled.iter().enumerate() {
        if index == selected_index {
            continue;
        }
        match entry {
            StoredLineup::System { system_key, .. } => other_media.extend(system_media_types(*system_key)),
            StoredLineup::Custom { identity } => other_custom_ids.push(identity.id),
        }
    }
    if !other_media.is_empty() {
        let mut query = eligible_watchlists_query(cutoff);
        query
            .and_where(Expr::col((watchlist_stats::Entity, watchlist_stats::Column::NextMediaType)).is_in(other_media))
            .limit(1);
        if database.query_one(&query).await?.is_some() {
            return Ok(true);
        }
    }
    if !other_custom_ids.is_empty() {
        let mut query = eligible_watchlists_query(cutoff);
        query
            .inner_join(
                lineup_watchlists::Entity,
                Expr::col((lineup_watchlists::Entity, lineup_watchlists::Column::WatchlistId))
                    .equals((watchlists::Entity, watchlists::Column::Id)),
            )
            .and_where(
                Expr::col((lineup_watchlists::Entity, lineup_watchlists::Column::LineupId)).is_in(other_custom_ids),
            )
            .limit(1);
        if database.query_one(&query).await?.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

impl RotationQueue {
    async fn load_all<C: ConnectionTrait>(
        database: &C,
        enabled: &[StoredLineup],
        cutoff: &CooldownCutoff,
        limit: usize,
    ) -> Result<HashMap<i64, Self>, DbErr> {
        let rotating_rows = database.query_all(&select_rotating_watchlists(cutoff)).await?;
        if rotating_rows.is_empty() {
            return Ok(HashMap::new());
        }
        let mut system_lineup_by_key: HashMap<SystemLineupKey, i64> = HashMap::new();
        let mut enabled_custom_ids = Vec::new();
        for entry in enabled {
            match entry {
                StoredLineup::System { identity, system_key } => {
                    system_lineup_by_key.insert(*system_key, identity.id);
                }
                StoredLineup::Custom { identity } => enabled_custom_ids.push(identity.id),
            }
        }
        let mut queues: HashMap<i64, Self> = HashMap::with_capacity(enabled.len());
        let mut rank_by_watchlist: HashMap<i64, usize> = HashMap::with_capacity(rotating_rows.len());
        for (rank_index, row) in rotating_rows.into_iter().enumerate() {
            let watchlist_id: i64 = row.try_get_by_index(0)?;
            let next_media: Option<MediaType> = row.try_get("", NEXT_MEDIA_TYPE)?;
            let Some(media_type) = next_media else {
                continue;
            };
            rank_by_watchlist.insert(watchlist_id, rank_index);
            let key = SystemLineupKey::for_media_type(media_type);
            if let Some(&lineup_id) = system_lineup_by_key.get(&key) {
                let queue = queues.entry(lineup_id).or_default();
                queue.eligible_count += 1;
                if queue.watchlist_ids.len() < limit {
                    queue.watchlist_ids.push(watchlist_id);
                }
            }
        }
        if !enabled_custom_ids.is_empty() {
            let memberships_query = Query::select()
                .columns([lineup_watchlists::Column::LineupId, lineup_watchlists::Column::WatchlistId])
                .from(lineup_watchlists::Entity)
                .and_where(Expr::col(lineup_watchlists::Column::LineupId).is_in(enabled_custom_ids))
                .to_owned();
            let mut custom_ranked: HashMap<i64, Vec<(usize, i64)>> = HashMap::new();
            for row in database.query_all(&memberships_query).await? {
                let lineup_id: i64 = row.try_get_by_index(0)?;
                let watchlist_id: i64 = row.try_get_by_index(1)?;
                if let Some(&rank_index) = rank_by_watchlist.get(&watchlist_id) {
                    custom_ranked.entry(lineup_id).or_default().push((rank_index, watchlist_id));
                }
            }
            for (lineup_id, mut ranked) in custom_ranked {
                let eligible_count = ranked.len();
                if ranked.len() > limit {
                    ranked.select_nth_unstable_by_key(limit, |&(rank_index, _)| rank_index);
                    ranked.truncate(limit);
                }
                ranked.sort_unstable_by_key(|&(rank_index, _)| rank_index);
                queues.insert(
                    lineup_id,
                    Self { eligible_count, watchlist_ids: ranked.into_iter().map(|(_, id)| id).collect() },
                );
            }
        }
        Ok(queues)
    }
}

impl WatchNow {
    pub async fn load(lists: &Watchlists, selected_key: Option<&str>) -> Result<Self, DbErr> {
        sync_dirty_stats(&lists.0).await?;
        let (transaction, configured) = begin_seeded_read(&lists.0).await?;
        let cutoff = CooldownCutoff::current();
        let enabled: Vec<_> = configured.into_iter().filter(|entry| entry.identity().enabled).collect();
        if let Some(trimmed_key) = selected_key.map(str::trim).filter(|key| !key.is_empty())
            && let Some(selected_index) =
                enabled.iter().position(|entry| watch_now_key(entry.reference()) == trimmed_key)
        {
            let mut ids =
                load_single_lineup_ids(&transaction, &enabled[selected_index], &cutoff, UPCOMING_LIMIT + 1).await?;
            if !ids.is_empty() {
                let has_more = ids.len() > UPCOMING_LIMIT;
                ids.truncate(UPCOMING_LIMIT);
                let other_lineups_visible =
                    has_other_visible_lineup(&transaction, &enabled, selected_index, &cutoff).await?;
                let next_up = summaries_by_ids(&transaction, &ids).await?;
                transaction.commit().await?;
                let entry = &enabled[selected_index];
                return Ok(Self::Stage(StagedLineup {
                    identity: entry.identity().clone(),
                    reference: entry.reference(),
                    next_up,
                    has_more,
                    other_lineups_visible,
                }));
            }
        }
        let mut queues = RotationQueue::load_all(&transaction, &enabled, &cutoff, UPCOMING_LIMIT).await?;
        let mut visible: Vec<_> = enabled
            .into_iter()
            .filter_map(|entry| queues.remove(&entry.identity().id).map(|queue| (entry, queue)))
            .collect();
        let watch_now = if visible.is_empty() {
            Self::Empty
        } else if visible.len() == 1 {
            let (entry, queue) = visible.swap_remove(0);
            Self::Stage(StagedLineup {
                identity: entry.identity().clone(),
                reference: entry.reference(),
                next_up: summaries_by_ids(&transaction, &queue.watchlist_ids).await?,
                has_more: queue.eligible_count > UPCOMING_LIMIT,
                other_lineups_visible: false,
            })
        } else {
            for (_, queue) in &mut visible {
                queue.watchlist_ids.truncate(FEATURED_LIMIT);
            }
            let mut shown: Vec<_> = visible.iter().flat_map(|(_, queue)| &queue.watchlist_ids).copied().collect();
            shown.sort_unstable();
            shown.dedup();
            let summaries = summaries_by_ids(&transaction, &shown).await?;
            let by_id: HashMap<_, _> = summaries.iter().map(|summary| (summary.watchlist.id, summary)).collect();
            Self::Picker(
                visible
                    .into_iter()
                    .map(|(entry, queue)| {
                        let reference = entry.reference();
                        let (StoredLineup::System { identity, .. } | StoredLineup::Custom { identity }) = entry;
                        LineupPreview {
                            identity,
                            reference,
                            eligible_count: queue.eligible_count,
                            next_up: queue
                                .watchlist_ids
                                .iter()
                                .filter_map(|id| by_id.get(id).map(|summary| (*summary).clone()))
                                .collect(),
                        }
                    })
                    .collect(),
            )
        };
        transaction.commit().await?;
        Ok(watch_now)
    }
}

pub(super) struct RankedLineup {
    entry: StoredLineup,
    pub configured: Vec<i64>,
    pub eligible: Vec<i64>,
}

impl RankedLineup {
    pub(super) fn build(
        entry: StoredLineup,
        ranks: &[WatchlistRank],
        memberships: &HashMap<i64, HashSet<i64>>,
        cutoff: &CooldownCutoff,
    ) -> Self {
        let rotating: Vec<_> = ranks
            .iter()
            .filter(|rank| {
                rank.next_media_type.is_some() && !rank.watchlist.is_paused() && !rank.watchlist.is_cooling_down(cutoff)
            })
            .collect();
        let (configured, eligible) = match &entry {
            StoredLineup::System { system_key, .. } => (
                Vec::new(),
                rotating
                    .iter()
                    .filter(|rank| {
                        rank.next_media_type.is_some_and(|media| SystemLineupKey::for_media_type(media) == *system_key)
                    })
                    .map(|rank| rank.watchlist.id)
                    .collect(),
            ),
            StoredLineup::Custom { identity } => {
                let members = memberships.get(&identity.id);
                let has = |rank: &&WatchlistRank| members.is_some_and(|set| set.contains(&rank.watchlist.id));
                (
                    ranks.iter().filter(has).map(|rank| rank.watchlist.id).collect(),
                    rotating.iter().copied().filter(has).map(|rank| rank.watchlist.id).collect(),
                )
            }
        };
        Self { entry, configured, eligible }
    }

    pub(super) fn into_lineup(self, summaries: &HashMap<i64, &WatchlistSummary>) -> Lineup {
        let map_ids =
            |ids: &[i64]| ids.iter().filter_map(|id| summaries.get(id).map(|summary| (*summary).clone())).collect();
        let eligible_watchlists = map_ids(&self.eligible);
        match self.entry {
            StoredLineup::System { identity, system_key } => {
                Lineup::System(SystemLineup { identity, system_key, eligible_watchlists })
            }
            StoredLineup::Custom { identity } => Lineup::Custom(CustomLineup {
                identity,
                configured_watchlists: map_ids(&self.configured),
                eligible_watchlists,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::entities::lineup_kind::LineupKind;
    use crate::features::watchlists::{WatchlistRecord, test_record};
    use proptest::prelude::*;

    const CUTOFF: &str = "2026-06-15 12:00:00.000";

    #[derive(Clone, Debug)]
    struct Spec {
        media_type: Option<MediaType>,
        paused: bool,
        cooling: bool,
        fresh_entry: bool,
        in_custom: bool,
    }

    fn spec_strategy() -> impl Strategy<Value = Spec> {
        (
            prop::option::of(prop::sample::select(MediaType::ALL.to_vec())),
            any::<bool>(),
            any::<bool>(),
            any::<bool>(),
            any::<bool>(),
        )
            .prop_map(|(media_type, paused, cooling, fresh_entry, in_custom)| Spec {
                media_type,
                paused,
                cooling,
                fresh_entry,
                in_custom,
            })
    }

    fn build_ranks(specs: &[Spec]) -> (Vec<WatchlistRank>, HashMap<i64, HashSet<i64>>) {
        let (mut ranks, mut members) = (Vec::with_capacity(specs.len()), HashSet::new());
        for (index, spec) in specs.iter().enumerate() {
            let id = TryFrom::try_from(index + 1).unwrap();
            let last_watched_at =
                Some(if spec.cooling { "2026-06-15 12:30:00.000" } else { "2026-06-15 11:00:00.000" }.to_owned());
            if spec.in_custom {
                members.insert(id);
            }
            ranks.push(WatchlistRank {
                watchlist: WatchlistRecord {
                    created_at: format!("2024-01-{:02} 00:00:00", (index % 28) + 1),
                    rotation_entry_position: spec.fresh_entry.then(|| last_watched_at.clone()).flatten(),
                    last_watched_at,
                    paused_at: spec.paused.then(|| "2026-06-14 00:00:00".to_owned()),
                    ..test_record(id, format!("List {id}"))
                },
                next_media_type: spec.media_type,
            });
        }
        (ranks, HashMap::from([(99, members)]))
    }

    fn is_subsequence(sub: &[i64], whole: &[i64]) -> bool {
        let mut cursor = whole.iter();
        sub.iter().all(|id| cursor.any(|candidate| candidate == id))
    }

    proptest! {
        #[test]
        fn system_lineups_partition_all_rotating_watchlists_without_overlap_and_preserve_order(specs in prop::collection::vec(spec_strategy(), 0..40)) {
            let cutoff = CooldownCutoff::from_timestamp(CUTOFF);
            let (ranks, memberships) = build_ranks(&specs);
            let all_ids: Vec<i64> = ranks.iter().map(|rank| rank.watchlist.id).collect();
            let expected: HashSet<i64> = ranks.iter().filter(|rank| rank.next_media_type.is_some() && !rank.watchlist.is_paused() && !rank.watchlist.is_cooling_down(&cutoff)).map(|rank| rank.watchlist.id).collect();
            let mut seen = HashSet::new();
            for (index, key) in SystemLineupKey::ALL.into_iter().enumerate() {
                let id = TryFrom::try_from(index + 1).unwrap();
                let entry = StoredLineup::System { identity: lineups::Model { id, kind: LineupKind::System, system_key: Some(key), name: key.as_str().to_owned(), enabled: true, rank: id }, system_key: key };
                let ranked = RankedLineup::build(entry, &ranks, &memberships, &cutoff);
                prop_assert!(ranked.configured.is_empty() && is_subsequence(&ranked.eligible, &all_ids));
                for id in ranked.eligible {
                    prop_assert!(seen.insert(id));
                    prop_assert_eq!(SystemLineupKey::for_media_type(ranks[usize::try_from(id - 1).unwrap()].next_media_type.unwrap()), key);
                }
            }
            prop_assert_eq!(seen, expected);
        }
        #[test]
        fn custom_lineup_eligible_is_always_ordered_rotating_subset_of_configured(specs in prop::collection::vec(spec_strategy(), 0..40)) {
            let cutoff = CooldownCutoff::from_timestamp(CUTOFF);
            let (ranks, memberships) = build_ranks(&specs);
            let all_ids: Vec<i64> = ranks.iter().map(|rank| rank.watchlist.id).collect();
            let entry = StoredLineup::Custom { identity: lineups::Model { id: 99, kind: LineupKind::Custom, system_key: None, name: "Weekend".to_owned(), enabled: true, rank: 99 } };
            let ranked = RankedLineup::build(entry, &ranks, &memberships, &cutoff);
            prop_assert!(is_subsequence(&ranked.configured, &all_ids) && is_subsequence(&ranked.eligible, &ranked.configured));
            for &id in &ranked.eligible {
                let rank = &ranks[usize::try_from(id - 1).unwrap()];
                prop_assert!(rank.next_media_type.is_some() && !rank.watchlist.is_paused() && !rank.watchlist.is_cooling_down(&cutoff));
            }
        }
    }
}
