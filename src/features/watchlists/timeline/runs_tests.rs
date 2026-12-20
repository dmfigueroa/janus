use super::*;
use crate::features::watchlists::MediaType;
use crate::features::watchlists::timeline::span::{build_sections, item_year};
use proptest::prelude::*;

fn make_item(id: i64, is_watched: bool, release_date: Option<String>) -> WatchlistItem {
    WatchlistItem {
        id,
        watchlist_id: 1,
        tmdb_id: format!("id-{id}"),
        source: "tmdb".into(),
        media_type: MediaType::Movie,
        title: format!("Item {id}"),
        parent_id: None,
        parent_title: None,
        season: None,
        episode: None,
        poster_path: None,
        release_date,
        vote_average: None,
        runtime: None,
        custom_rank: Some(id),
        is_watched,
        authors: None,
        added_at: "2024-01-01 00:00:00".into(),
    }
}

fn date_strategy() -> impl Strategy<Value = Option<String>> {
    prop_oneof![
        Just(None),
        Just(Some(String::new())),
        Just(Some("2020-01-15".to_owned())),
        Just(Some("2020-09-01".to_owned())),
        Just(Some("2021-03-10".to_owned())),
        Just(Some("2024-11-20".to_owned())),
    ]
}

fn items_strategy() -> impl Strategy<Value = Vec<WatchlistItem>> {
    prop::collection::vec((any::<bool>(), date_strategy()), 0..45).prop_map(|specs| {
        specs
            .into_iter()
            .enumerate()
            .map(|(index, (watched, date))| {
                make_item(i64::try_from(index + 1).unwrap(), watched, date)
            })
            .collect()
    })
}

fn run_item_ids(run: &Run) -> Vec<i64> {
    match &run.kind {
        RunKind::Visible(rows) => rows.iter().map(|row| row.id).collect(),
        RunKind::Watched(watched) => watched.item_ids.clone(),
    }
}

proptest! {
    #[test]
    fn group_items_partitions_losslessly_with_maximal_adjacent_runs(
        items in items_strategy(),
        release_mode in any::<bool>(),
    ) {
        let refs: Vec<&WatchlistItem> = items.iter().collect();
        let groups = group_items(&refs, release_mode);

        let flattened: Vec<i64> = groups
            .iter()
            .flat_map(|group| group.items.iter().map(|item| item.id))
            .collect();
        let expected: Vec<i64> = items.iter().map(|item| item.id).collect();
        prop_assert_eq!(flattened, expected);

        for group in &groups {
            prop_assert!(!group.items.is_empty());
            for item in &group.items {
                prop_assert_eq!(item.is_watched, group.watched);
                if release_mode && !group.watched {
                    prop_assert_eq!(item_year(item), group.year.as_str());
                }
            }
        }

        for pair in groups.windows(2) {
            if release_mode && !pair[0].watched && !pair[1].watched {
                prop_assert_ne!(&pair[0].year, &pair[1].year);
            } else {
                prop_assert_ne!(pair[0].watched, pair[1].watched);
            }
        }
    }

    #[test]
    fn build_sections_preserves_item_order_and_respects_unwatched_and_expanded_ids(
        items in items_strategy(),
        custom in any::<bool>(),
        unwatched in any::<bool>(),
        expanded_mask in prop::collection::vec(any::<bool>(), 0..45),
    ) {
        let refs: Vec<&WatchlistItem> = items.iter().collect();
        let expanded: Vec<i64> = items
            .iter()
            .zip(expanded_mask.iter().copied().chain(std::iter::repeat(false)))
            .filter_map(|(item, keep)| keep.then_some(item.id))
            .collect();
        let sections = build_sections(&refs, custom, unwatched, &expanded);

        let all_runs: Vec<&Run> = match &sections {
            TimelineSections::Custom(runs) => {
                prop_assert!(custom);
                runs.iter().collect()
            }
            TimelineSections::Release(release_sections) => {
                prop_assert!(!custom);
                for pair in release_sections.windows(2) {
                    if let (ReleaseSection::Year(left), ReleaseSection::Year(right)) = (&pair[0], &pair[1]) {
                        prop_assert_ne!(&left.year, &right.year);
                    }
                    prop_assert!(
                        !matches!((&pair[0], &pair[1]), (ReleaseSection::WatchedSpan(_), ReleaseSection::WatchedSpan(_))),
                        "adjacent watched spans must be merged"
                    );
                }
                release_sections
                    .iter()
                    .flat_map(|section| match section {
                        ReleaseSection::Year(group) => group.runs.iter().collect::<Vec<_>>(),
                        ReleaseSection::WatchedSpan(run) => vec![run],
                    })
                    .collect()
            }
        };

        let flattened: Vec<i64> = all_runs.iter().flat_map(|run| run_item_ids(run)).collect();
        let expected: Vec<i64> = items.iter().map(|item| item.id).collect();
        prop_assert_eq!(flattened, expected);

        for run in all_runs {
            if !unwatched {
                prop_assert!(!run.is_watched());
            } else if let RunKind::Watched(watched) = &run.kind {
                let should_be_eager = watched.item_ids.iter().any(|id| expanded.contains(id));
                prop_assert_eq!(run.is_open(), should_be_eager);
                prop_assert_eq!(watched.first_id, watched.item_ids[0]);
                if watched.span.is_some() && should_be_eager {
                    prop_assert!(matches!(watched.body, WatchedRunBody::YearGroups(_)));
                }
            }
        }
    }
}
