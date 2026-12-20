use super::format::display_year_str;
use super::storage::{self, ItemStub};
use super::{ItemOrderMode, TimelineFilters, WatchlistItem, Watchlists, summary};
use sea_orm::{DbErr, TransactionTrait};
use std::collections::{HashMap, HashSet};

pub(crate) enum WatchedPatchSnapshot {
    FullReload,
    Surgical(Box<SurgicalWatchedSnapshot>),
}

pub(crate) struct SurgicalWatchedSnapshot {
    pub watchlist_id: i64,
    pub custom_order: bool,
    pub total_items: i64,
    pub watched_items: i64,
    pub progress: u64,
    pub edit: PatchEdit<WatchlistItem, WatchedRunItems>,
    pub other_up_next: Option<WatchlistItem>,
    pub new_up_next_id: Option<i64>,
    pub focus_param: Option<i64>,
    pub focused_item: Option<WatchlistItem>,
    pub default_focused_item: Option<WatchlistItem>,
    pub focus_pick_items: Vec<WatchlistItem>,
}

pub(crate) struct WatchedRunItems {
    pub first_id: i64,
    pub item_ids: Vec<i64>,
    pub eager_items: Option<Vec<WatchlistItem>>,
}

pub(crate) enum PatchEdit<I, R> {
    None,
    ReplaceRow(I),
    CollapseItemIntoRun { item_id: i64, run: R },
    MergeIntoPreviousRun { item_id: i64, run: R },
    MergeIntoNextRun { item_id: i64, next_first_id: i64, run: R },
    BridgeRuns { item_id: i64, next_first_id: i64, run: R },
    SplitRun { old_first_id: i64, left: Option<R>, item: Box<I>, right: Option<R> },
}

impl<I, R> PatchEdit<I, R> {
    pub(crate) fn map_ref<I2, R2>(
        &self,
        mut map_item: impl FnMut(&I) -> I2,
        mut map_run: impl FnMut(&R) -> R2,
    ) -> PatchEdit<I2, R2> {
        match self {
            Self::None => PatchEdit::None,
            Self::ReplaceRow(item) => PatchEdit::ReplaceRow(map_item(item)),
            Self::CollapseItemIntoRun { item_id, run } => {
                PatchEdit::CollapseItemIntoRun { item_id: *item_id, run: map_run(run) }
            }
            Self::MergeIntoPreviousRun { item_id, run } => {
                PatchEdit::MergeIntoPreviousRun { item_id: *item_id, run: map_run(run) }
            }
            Self::MergeIntoNextRun { item_id, next_first_id, run } => {
                PatchEdit::MergeIntoNextRun { item_id: *item_id, next_first_id: *next_first_id, run: map_run(run) }
            }
            Self::BridgeRuns { item_id, next_first_id, run } => {
                PatchEdit::BridgeRuns { item_id: *item_id, next_first_id: *next_first_id, run: map_run(run) }
            }
            Self::SplitRun { old_first_id, left, item, right } => PatchEdit::SplitRun {
                old_first_id: *old_first_id,
                left: left.as_ref().map(&mut map_run),
                item: Box::new(map_item(item)),
                right: right.as_ref().map(map_run),
            },
        }
    }
}

impl Watchlists {
    pub(crate) async fn watched_patch_snapshot(
        &self,
        watchlist_id: i64,
        item_id: i64,
        filters: &TimelineFilters,
        old_focus: Option<i64>,
        changed: bool,
    ) -> Result<Option<WatchedPatchSnapshot>, DbErr> {
        if !changed && filters.unwatched {
            return Ok(Some(WatchedPatchSnapshot::FullReload));
        }
        let normalized_query = filters.query.trim().to_ascii_lowercase();
        let transaction = self.0.begin().await?;
        let Some(mode) = storage::item_order_mode(&transaction, watchlist_id).await? else {
            return Ok(None);
        };
        let custom_order = mode == ItemOrderMode::Custom;
        let stubs = storage::item_stubs(&transaction, watchlist_id, mode, &normalized_query).await?;
        let counts = if normalized_query.is_empty() {
            storage::ItemCounts {
                total_items: stubs.len() as i64,
                watched_items: stubs.iter().filter(|stub| stub.is_watched).count() as i64,
            }
        } else {
            storage::counts_for(&transaction, &[watchlist_id]).await?.remove(&watchlist_id).unwrap_or_default()
        };
        let Some(planned) = plan_watched_patch(&stubs, item_id, custom_order, filters, old_focus, changed) else {
            transaction.commit().await?;
            return Ok(Some(WatchedPatchSnapshot::FullReload));
        };
        let fetched = storage::items_by_ids(&transaction, watchlist_id, &planned.needed_ids()).await?;
        transaction.commit().await?;
        let items: HashMap<i64, WatchlistItem> = fetched.into_iter().map(|item| (item.id, item)).collect();
        let Some(edit) = build_edit(&planned, &items) else {
            return Ok(Some(WatchedPatchSnapshot::FullReload));
        };
        let get = |id: Option<i64>| id.and_then(|item_id| items.get(&item_id).cloned());
        Ok(Some(WatchedPatchSnapshot::Surgical(Box::new(SurgicalWatchedSnapshot {
            watchlist_id,
            custom_order,
            total_items: counts.total_items,
            watched_items: counts.watched_items,
            progress: summary::progress(counts.total_items, counts.watched_items),
            edit,
            other_up_next: get(planned.other_up_next_id),
            new_up_next_id: planned.new_up_next_id,
            focus_param: planned.focus_param,
            focused_item: get(planned.focus_param),
            default_focused_item: get(planned.default_focused_id),
            focus_pick_items: planned.focus_pick_ids.into_iter().filter_map(|id| items.get(&id).cloned()).collect(),
        }))))
    }
}

struct WatchedNeighbors {
    target_watched: bool,
    left_ids: Vec<i64>,
    right_ids: Vec<i64>,
}

struct PatchPlan {
    item_id: i64,
    unwatched: bool,
    matched: bool,
    neighbors: Option<WatchedNeighbors>,
    other_up_next_id: Option<i64>,
    new_up_next_id: Option<i64>,
    focus_param: Option<i64>,
    default_focused_id: Option<i64>,
    focus_pick_ids: Vec<i64>,
    rendered_article_ids: HashSet<i64>,
}

impl PatchPlan {
    fn needed_ids(&self) -> Vec<i64> {
        let mut seen = self.rendered_article_ids.clone();
        seen.extend([self.other_up_next_id, self.focus_param, self.default_focused_id].into_iter().flatten());
        seen.extend(self.focus_pick_ids.iter().copied());
        seen.into_iter().collect()
    }
}

fn release_toggle_alters_year_groups(stubs: &[ItemStub], index: usize) -> bool {
    let target_year = stub_year(&stubs[index]);
    let left = (0..index).rev().take_while(|&cursor| stubs[cursor].is_watched).last().unwrap_or(index);
    let right = (index + 1..stubs.len())
        .take_while(|&cursor| stubs[cursor].is_watched)
        .last()
        .map_or(index + 1, |cursor| cursor + 1);
    let crosses_year =
        stubs[left..index].iter().chain(&stubs[index + 1..right]).any(|stub| stub_year(stub) != target_year);
    crosses_year
        || !(left > 0 && stub_year(&stubs[left - 1]) == target_year
            || right < stubs.len() && stub_year(&stubs[right]) == target_year)
}

fn plan_watched_patch(
    stubs: &[ItemStub],

    item_id: i64,

    custom_order: bool,

    filters: &TimelineFilters,

    old_focus: Option<i64>,

    changed: bool,
) -> Option<PatchPlan> {
    let position = stubs.iter().position(|stub| stub.id == item_id);
    if !custom_order
        && filters.unwatched
        && position.is_some_and(|index| release_toggle_alters_year_groups(stubs, index))
    {
        return None;
    }
    let old_up_next_id =
        stubs.iter().find(|stub| !((changed && stub.id == item_id) ^ stub.is_watched)).map(|stub| stub.id);
    let new_up_next_id = stubs.iter().find(|stub| !stub.is_watched).map(|stub| stub.id);
    let other_up_next_id = match (old_up_next_id, new_up_next_id) {
        (old, new) if old == new => None,
        (old, new) if old == Some(item_id) => new,
        (old, new) if new == Some(item_id) => old,
        _ => None,
    };
    let has_id = |target_id: i64| stubs.iter().any(|stub| stub.id == target_id);
    let target_watched = position.is_some_and(|index| stubs[index].is_watched);
    let focus_param = (!(filters.unwatched && target_watched && old_focus == Some(item_id)))
        .then_some(old_focus)
        .flatten()
        .filter(|&id| has_id(id));
    let first_id = (!filters.unwatched).then(|| stubs.first().map(|stub| stub.id)).flatten();
    let old_active_focus = old_focus.filter(|&id| has_id(id)).or(old_up_next_id).or(first_id);
    let default_focused_id = new_up_next_id.or(first_id);
    let new_active_focus = focus_param.or(default_focused_id);
    let neighbors = position.filter(|_| filters.unwatched).map(|index| find_neighbors(stubs, index, custom_order));
    let rendered_article_ids = rendered_ids(position.is_some(), item_id, neighbors.as_ref(), focus_param);
    let focus_pick_ids = if filters.mode.is_reel() && old_active_focus != new_active_focus {
        [old_active_focus, new_active_focus]
            .into_iter()
            .flatten()
            .filter(|id| {
                !rendered_article_ids.contains(id)
                    && other_up_next_id != Some(*id)
                    && (!filters.unwatched
                        || stubs.iter().find(|stub| stub.id == *id).is_some_and(|stub| !stub.is_watched))
            })
            .collect()
    } else {
        Vec::new()
    };
    Some(PatchPlan {
        item_id,
        unwatched: filters.unwatched,
        matched: position.is_some(),
        neighbors,
        other_up_next_id,
        new_up_next_id,
        focus_param,
        default_focused_id,
        focus_pick_ids,
        rendered_article_ids,
    })
}

fn build_edit(
    plan: &PatchPlan,

    items: &HashMap<i64, WatchlistItem>,
) -> Option<PatchEdit<WatchlistItem, WatchedRunItems>> {
    if !plan.matched {
        return Some(PatchEdit::None);
    }
    if !plan.unwatched {
        return Some(PatchEdit::ReplaceRow(items.get(&plan.item_id)?.clone()));
    }
    let neighbors = plan.neighbors.as_ref()?;
    if neighbors.target_watched {
        let combined: Vec<i64> = neighbors
            .left_ids
            .iter()
            .copied()
            .chain(std::iter::once(plan.item_id))
            .chain(neighbors.right_ids.iter().copied())
            .collect();
        let run = build_run(combined, plan.focus_param, items)?;
        return Some(match (neighbors.left_ids.first().copied(), neighbors.right_ids.first().copied()) {
            (None, None) => PatchEdit::CollapseItemIntoRun { item_id: plan.item_id, run },
            (Some(_), None) => PatchEdit::MergeIntoPreviousRun { item_id: plan.item_id, run },
            (None, Some(next_first_id)) => PatchEdit::MergeIntoNextRun { item_id: plan.item_id, next_first_id, run },
            (Some(_), Some(next_first_id)) => PatchEdit::BridgeRuns { item_id: plan.item_id, next_first_id, run },
        });
    }
    let side_run = |ids: &Vec<i64>| {
        if ids.is_empty() { Some(None) } else { build_run(ids.clone(), plan.focus_param, items).map(Some) }
    };
    Some(PatchEdit::SplitRun {
        old_first_id: neighbors.left_ids.first().copied().unwrap_or(plan.item_id),
        left: side_run(&neighbors.left_ids)?,
        item: Box::new(items.get(&plan.item_id)?.clone()),
        right: side_run(&neighbors.right_ids)?,
    })
}

fn find_neighbors(stubs: &[ItemStub], index: usize, custom_order: bool) -> WatchedNeighbors {
    let target = &stubs[index];
    let matches = |cursor: usize| stubs[cursor].is_watched && same_container(&stubs[cursor], target, custom_order);
    let left_start = (0..index).rev().take_while(|&cursor| matches(cursor)).last().unwrap_or(index);
    let right_end =
        (index + 1..stubs.len()).take_while(|&cursor| matches(cursor)).last().map_or(index + 1, |cursor| cursor + 1);
    WatchedNeighbors {
        target_watched: target.is_watched,
        left_ids: stubs[left_start..index].iter().map(|stub| stub.id).collect(),
        right_ids: stubs[index + 1..right_end].iter().map(|stub| stub.id).collect(),
    }
}

fn rendered_ids(
    matched: bool,

    item_id: i64,

    neighbors: Option<&WatchedNeighbors>,

    focus_param: Option<i64>,
) -> HashSet<i64> {
    let mut ids = HashSet::new();
    if !matched {
        return ids;
    }
    let Some(neighbors) = neighbors else {
        ids.insert(item_id);
        return ids;
    };
    let focused = |list: &[i64]| focus_param.is_some_and(|id| list.contains(&id));
    if neighbors.target_watched {
        if focus_param == Some(item_id) || focused(&neighbors.left_ids) || focused(&neighbors.right_ids) {
            ids.extend(
                neighbors
                    .left_ids
                    .iter()
                    .copied()
                    .chain(std::iter::once(item_id))
                    .chain(neighbors.right_ids.iter().copied()),
            );
        }
    } else {
        ids.insert(item_id);
        for side in [&neighbors.left_ids, &neighbors.right_ids] {
            if focused(side) {
                ids.extend(side.iter().copied());
            }
        }
    }
    ids
}

fn build_run(
    item_ids: Vec<i64>,

    focus_param: Option<i64>,

    items: &HashMap<i64, WatchlistItem>,
) -> Option<WatchedRunItems> {
    let first_id = item_ids.first().copied().unwrap_or(0);
    let eager_items = if focus_param.is_some_and(|id| item_ids.contains(&id)) {
        Some(item_ids.iter().map(|id| items.get(id).cloned()).collect::<Option<Vec<_>>>()?)
    } else {
        None
    };
    Some(WatchedRunItems { first_id, item_ids, eager_items })
}

fn stub_year(stub: &ItemStub) -> &str {
    display_year_str(stub.release_date.as_deref().unwrap_or(""))
}

fn same_container(left: &ItemStub, right: &ItemStub, custom_order: bool) -> bool {
    custom_order || stub_year(left) == stub_year(right)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::watchlists::{TimelineFilters, test_item};
    use proptest::prelude::*;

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
            specs in specs_strategy(), target_raw in any::<usize>(), custom_order in any::<bool>(),
            unwatched in any::<bool>(), focus_raw in prop::option::of(0_usize..25),
        ) {
            let items: Vec<WatchlistItem> = specs.into_iter().enumerate()
                .map(|(index, (watched, date))| test_item(i64::try_from(index + 1).unwrap(), watched, date)).collect();
            let stubs: Vec<ItemStub> = items.iter().map(|item| ItemStub {
                id: item.id, title: item.title.clone(), is_watched: item.is_watched, release_date: item.release_date.clone(),
            }).collect();
            let target_index = target_raw % items.len();
            let target_id = items[target_index].id;
            let old_focus = focus_raw.map(|raw| items[raw % items.len()].id);
            let maybe_plan = plan_watched_patch(&stubs, target_id, custom_order, &TimelineFilters::new("", unwatched), old_focus, true);
            if !custom_order && unwatched && release_toggle_alters_year_groups(&stubs, target_index) {
                prop_assert!(maybe_plan.is_none());
                return Ok(());
            }
            let plan = maybe_plan.expect("expected surgical patch plan");
            let needed: HashSet<i64> = plan.needed_ids().into_iter().collect();
            let subset: HashMap<i64, WatchlistItem> = items.iter().filter(|item| needed.contains(&item.id)).map(|item| (item.id, item.clone())).collect();
            let edit = build_edit(&plan, &subset).expect("needed_ids must supply every item build_edit requires");
            prop_assert_eq!(plan.new_up_next_id, stubs.iter().find(|stub| !stub.is_watched).map(|stub| stub.id));
            let ok = if !unwatched {
                matches!(edit, PatchEdit::ReplaceRow(row) if row.id == target_id)
            } else if stubs[target_index].is_watched {
                let has_left = target_index > 0 && stubs[target_index - 1].is_watched && same_container(&stubs[target_index - 1], &stubs[target_index], custom_order);
                let has_right = target_index + 1 < stubs.len() && stubs[target_index + 1].is_watched && same_container(&stubs[target_index + 1], &stubs[target_index], custom_order);
                match (has_left, has_right) {
                    (false, false) => matches!(edit, PatchEdit::CollapseItemIntoRun { item_id, .. } if item_id == target_id),
                    (true, false) => matches!(edit, PatchEdit::MergeIntoPreviousRun { item_id, .. } if item_id == target_id),
                    (false, true) => matches!(edit, PatchEdit::MergeIntoNextRun { item_id, .. } if item_id == target_id),
                    (true, true) => matches!(edit, PatchEdit::BridgeRuns { item_id, .. } if item_id == target_id),
                }
            } else {
                matches!(edit, PatchEdit::SplitRun { ref item, .. } if item.id == target_id)
            };
            prop_assert!(ok, "unexpected patch edit for {target_id}");
        }
    }
}
