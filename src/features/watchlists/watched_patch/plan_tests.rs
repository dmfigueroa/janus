use super::*;
use crate::features::watchlists::{MediaType, TimelineFilters};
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

fn same_container(left: &ItemStub, right: &ItemStub, custom_order: bool) -> bool {
    custom_order || stub_year(left) == stub_year(right)
}

fn stub_from(item: &WatchlistItem) -> ItemStub {
    ItemStub {
        id: item.id,
        title: item.title.clone(),
        is_watched: item.is_watched,
        release_date: item.release_date.clone(),
    }
}

fn specs_strategy() -> impl Strategy<Value = Vec<(bool, Option<String>)>> {
    let dates = prop_oneof![
        Just(None),
        Just(Some("2020-01-01".to_owned())),
        Just(Some("2020-08-01".to_owned())),
        Just(Some("2021-01-01".to_owned())),
    ];
    prop::collection::vec((any::<bool>(), dates), 1..25)
}

proptest! {
    #[test]
    fn watched_patch_plan_matches_adjacent_run_topology_and_fetches_all_required_items(
        specs in specs_strategy(),
        target_raw in any::<usize>(),
        custom_order in any::<bool>(),
        unwatched in any::<bool>(),
        focus_raw in prop::option::of(0_usize..25),
    ) {
        let items: Vec<WatchlistItem> = specs
            .into_iter()
            .enumerate()
            .map(|(index, (watched, date))| {
                make_item(i64::try_from(index + 1).unwrap(), watched, date)
            })
            .collect();
        let stubs: Vec<ItemStub> = items.iter().map(stub_from).collect();
        let target_index = target_raw % items.len();
        let target_id = items[target_index].id;
        let old_focus = focus_raw.map(|raw| items[raw % items.len()].id);
        let filters = TimelineFilters::new("", unwatched);

        let maybe_plan = plan_watched_patch(&stubs, target_id, custom_order, &filters, old_focus, true);
        if !custom_order && unwatched && release_toggle_alters_year_groups(&stubs, target_index) {
            prop_assert!(maybe_plan.is_none());
            return Ok(());
        }
        let plan = maybe_plan.expect("expected surgical patch plan");
        let needed: HashSet<i64> = plan.needed_ids().into_iter().collect();
        let subset: HashMap<i64, WatchlistItem> = items
            .iter()
            .filter(|item| needed.contains(&item.id))
            .map(|item| (item.id, item.clone()))
            .collect();

        let edit = build_edit(&plan, &subset).expect("needed_ids must supply every item build_edit requires");
        let expected_up_next = stubs.iter().find(|stub| !stub.is_watched).map(|stub| stub.id);
        prop_assert_eq!(plan.new_up_next_id, expected_up_next);

        if !unwatched {
            prop_assert!(
                matches!(edit, TimelineEdit::ReplaceRow(row) if row.id == target_id),
                "expected ReplaceRow for {target_id}"
            );
        } else if stubs[target_index].is_watched {
            let has_left = target_index > 0
                && stubs[target_index - 1].is_watched
                && same_container(&stubs[target_index - 1], &stubs[target_index], custom_order);
            let has_right = target_index + 1 < stubs.len()
                && stubs[target_index + 1].is_watched
                && same_container(&stubs[target_index + 1], &stubs[target_index], custom_order);
            match (has_left, has_right) {
                (false, false) => prop_assert!(
                    matches!(edit, TimelineEdit::CollapseItemIntoRun { item_id, .. } if item_id == target_id),
                    "expected CollapseItemIntoRun for {target_id}"
                ),
                (true, false) => prop_assert!(
                    matches!(edit, TimelineEdit::MergeIntoPreviousRun { item_id, .. } if item_id == target_id),
                    "expected MergeIntoPreviousRun for {target_id}"
                ),
                (false, true) => prop_assert!(
                    matches!(edit, TimelineEdit::MergeIntoNextRun { item_id, .. } if item_id == target_id),
                    "expected MergeIntoNextRun for {target_id}"
                ),
                (true, true) => prop_assert!(
                    matches!(edit, TimelineEdit::BridgeRuns { item_id, .. } if item_id == target_id),
                    "expected BridgeRuns for {target_id}"
                ),
            }
        } else {
            prop_assert!(
                matches!(edit, TimelineEdit::SplitRun { ref item, .. } if item.id == target_id),
                "expected SplitRun for {target_id}"
            );
        }
    }
}
