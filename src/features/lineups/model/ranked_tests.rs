use super::*;
use crate::database::entities::{lineup_kind::LineupKind, lineups};
use crate::features::watchlists::{MediaType, WatchlistRecord, test_record};
use proptest::prelude::*;

const CUTOFF: &str = "2026-06-15 12:00:00.000";

fn system_entry(id: i64, system_key: SystemLineupKey) -> StoredLineup {
    StoredLineup::System {
        identity: lineups::Model {
            id,
            kind: LineupKind::System,
            system_key: Some(system_key),
            name: system_key.as_str().to_owned(),
            enabled: true,
            rank: id,
        },
        system_key,
    }
}
fn custom_entry(id: i64, name: &str) -> StoredLineup {
    StoredLineup::Custom {
        identity: lineups::Model {
            id,
            kind: LineupKind::Custom,
            system_key: None,
            name: name.to_owned(),
            enabled: true,
            rank: id,
        },
    }
}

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
        .prop_map(
            |(media_type, paused, cooling, fresh_entry, in_custom)| Spec {
                media_type,
                paused,
                cooling,
                fresh_entry,
                in_custom,
            },
        )
}

fn build_ranks(specs: &[Spec]) -> (Vec<WatchlistRank>, HashMap<i64, HashSet<i64>>) {
    let mut ranks = Vec::with_capacity(specs.len());
    let mut members = HashSet::new();
    for (index, spec) in specs.iter().enumerate() {
        let id = i64::try_from(index + 1).unwrap();
        let last_watched_at = Some(
            if spec.cooling {
                "2026-06-15 12:30:00.000"
            } else {
                "2026-06-15 11:00:00.000"
            }
            .to_owned(),
        );
        if spec.in_custom {
            members.insert(id);
        }
        ranks.push(WatchlistRank {
            watchlist: WatchlistRecord {
                created_at: format!("2024-01-{:02} 00:00:00", (index % 28) + 1),
                rotation_entry_position: spec
                    .fresh_entry
                    .then(|| last_watched_at.clone())
                    .flatten(),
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
    sub.iter().all(|id| cursor.any(|c| c == id))
}

proptest! {
    #[test]
    fn system_lineups_partition_all_rotating_watchlists_without_overlap_and_preserve_order(
        specs in prop::collection::vec(spec_strategy(), 0..40),
    ) {
        let cutoff = CooldownCutoff::from_timestamp(CUTOFF);
        let (ranks, memberships) = build_ranks(&specs);
        let all_ids: Vec<i64> = ranks.iter().map(|r| r.watchlist.id).collect();
        let expected_rotating: HashSet<i64> = ranks.iter()
            .filter(|r| r.next_media_type.is_some() && !r.watchlist.is_paused() && !r.watchlist.is_cooling_down(&cutoff))
            .map(|r| r.watchlist.id)
            .collect();
        let mut seen = HashSet::new();
        for (i, key) in SystemLineupKey::ALL.into_iter().enumerate() {
            let ranked = RankedLineup::build(system_entry(i64::try_from(i + 1).unwrap(), key), &ranks, &memberships, &cutoff);
            prop_assert!(ranked.configured.is_empty());
            prop_assert!(is_subsequence(&ranked.eligible, &all_ids));
            for id in ranked.eligible {
                prop_assert!(seen.insert(id), "watchlist {id} appeared in two system lineups");
                prop_assert_eq!(SystemLineupKey::for_media_type(ranks[usize::try_from(id - 1).unwrap()].next_media_type.unwrap()), key);
            }
        }
        prop_assert_eq!(seen, expected_rotating);
    }

    #[test]
    fn custom_lineup_eligible_is_always_ordered_rotating_subset_of_configured(
        specs in prop::collection::vec(spec_strategy(), 0..40),
    ) {
        let cutoff = CooldownCutoff::from_timestamp(CUTOFF);
        let (ranks, memberships) = build_ranks(&specs);
        let all_ids: Vec<i64> = ranks.iter().map(|r| r.watchlist.id).collect();
        let ranked = RankedLineup::build(custom_entry(99, "Weekend"), &ranks, &memberships, &cutoff);
        prop_assert!(is_subsequence(&ranked.configured, &all_ids));
        prop_assert!(is_subsequence(&ranked.eligible, &ranked.configured));
        for &id in &ranked.eligible {
            let rank = &ranks[usize::try_from(id - 1).unwrap()];
            prop_assert!(rank.next_media_type.is_some() && !rank.watchlist.is_paused() && !rank.watchlist.is_cooling_down(&cutoff));
        }
    }
}
