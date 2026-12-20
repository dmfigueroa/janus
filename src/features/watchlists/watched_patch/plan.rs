use std::collections::{HashMap, HashSet};

use super::super::format::display_year_str;
use super::super::storage::ItemStub;
use super::super::{TimelineFilters, WatchlistItem};
use super::{TimelineEdit, WatchedRunItems};

pub(super) struct WatchedNeighbors {
    target_watched: bool,
    left_ids: Vec<i64>,
    right_ids: Vec<i64>,
}

pub(super) struct PatchPlan {
    item_id: i64,
    unwatched: bool,
    matched: bool,
    neighbors: Option<WatchedNeighbors>,
    pub(super) other_up_next_id: Option<i64>,
    pub(super) new_up_next_id: Option<i64>,
    pub(super) focus_param: Option<i64>,
    pub(super) default_focused_id: Option<i64>,
    pub(super) focus_pick_ids: Vec<i64>,
    rendered_article_ids: HashSet<i64>,
}

impl PatchPlan {
    pub(super) fn needed_ids(&self) -> Vec<i64> {
        let mut seen = self.rendered_article_ids.clone();
        seen.extend(
            [
                self.other_up_next_id,
                self.focus_param,
                self.default_focused_id,
            ]
            .into_iter()
            .flatten(),
        );
        seen.extend(self.focus_pick_ids.iter().copied());
        seen.into_iter().collect()
    }
}

pub(super) fn plan_watched_patch(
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
    let was_watched = |stub: &ItemStub| (changed && stub.id == item_id) ^ stub.is_watched;
    let old_up_next_id = stubs
        .iter()
        .find(|stub| !was_watched(stub))
        .map(|stub| stub.id);
    let new_up_next_id = stubs
        .iter()
        .find(|stub| !stub.is_watched)
        .map(|stub| stub.id);
    let other_up_next_id = if old_up_next_id == new_up_next_id {
        None
    } else if old_up_next_id == Some(item_id) {
        new_up_next_id
    } else if new_up_next_id == Some(item_id) {
        old_up_next_id
    } else {
        None
    };

    let has_id = |target_id: i64| stubs.iter().any(|stub| stub.id == target_id);
    let effective_old_focus = old_focus.filter(|&id| has_id(id));
    let target_watched = position.is_some_and(|index| stubs[index].is_watched);
    let focus_param = if filters.unwatched && target_watched && old_focus == Some(item_id) {
        None
    } else {
        old_focus
    }
    .filter(|&id| has_id(id));

    let first_id = (!filters.unwatched)
        .then(|| stubs.first().map(|stub| stub.id))
        .flatten();
    let old_active_focus = effective_old_focus.or(old_up_next_id).or(first_id);
    let default_focused_id = new_up_next_id.or(first_id);
    let new_active_focus = focus_param.or(default_focused_id);

    let neighbors = position
        .filter(|_| filters.unwatched)
        .map(|index| find_neighbors(stubs, index, custom_order));
    let rendered_article_ids =
        rendered_ids(position.is_some(), item_id, neighbors.as_ref(), focus_param);
    let focus_pick_ids = if filters.mode.is_reel() && old_active_focus != new_active_focus {
        [old_active_focus, new_active_focus]
            .into_iter()
            .flatten()
            .filter(|id| {
                !rendered_article_ids.contains(id)
                    && other_up_next_id != Some(*id)
                    && (!filters.unwatched
                        || stubs
                            .iter()
                            .find(|stub| stub.id == *id)
                            .is_some_and(|stub| !stub.is_watched))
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

pub(super) fn build_edit(
    plan: &PatchPlan,
    items: &HashMap<i64, WatchlistItem>,
) -> Option<TimelineEdit> {
    if !plan.matched {
        return Some(TimelineEdit::None);
    }
    if !plan.unwatched {
        return Some(TimelineEdit::ReplaceRow(items.get(&plan.item_id)?.clone()));
    }
    let neighbors = plan.neighbors.as_ref()?;
    if neighbors.target_watched {
        let mut combined =
            Vec::with_capacity(neighbors.left_ids.len() + 1 + neighbors.right_ids.len());
        combined.extend(neighbors.left_ids.iter().copied());
        combined.push(plan.item_id);
        combined.extend(neighbors.right_ids.iter().copied());
        let run = build_run(combined, plan.focus_param, items)?;
        return Some(
            match (
                neighbors.left_ids.first().copied(),
                neighbors.right_ids.first().copied(),
            ) {
                (None, None) => TimelineEdit::CollapseItemIntoRun {
                    item_id: plan.item_id,
                    run,
                },
                (Some(prev_first_id), None) => TimelineEdit::MergeIntoPreviousRun {
                    prev_first_id,
                    item_id: plan.item_id,
                    run,
                },
                (None, Some(next_first_id)) => TimelineEdit::MergeIntoNextRun {
                    item_id: plan.item_id,
                    next_first_id,
                    run,
                },
                (Some(prev_first_id), Some(next_first_id)) => TimelineEdit::BridgeRuns {
                    prev_first_id,
                    item_id: plan.item_id,
                    next_first_id,
                    run,
                },
            },
        );
    }
    let old_first_id = neighbors.left_ids.first().copied().unwrap_or(plan.item_id);
    let left = build_side_run(&neighbors.left_ids, plan.focus_param, items).ok()?;
    let right = build_side_run(&neighbors.right_ids, plan.focus_param, items).ok()?;
    Some(TimelineEdit::SplitRun {
        old_first_id,
        left,
        item: items.get(&plan.item_id)?.clone(),
        right,
    })
}

fn find_neighbors(stubs: &[ItemStub], index: usize, custom_order: bool) -> WatchedNeighbors {
    let target = &stubs[index];
    let (left_start, right_end) = watched_bounds(stubs, index, |stub| {
        custom_order || stub_year(stub) == stub_year(target)
    });
    WatchedNeighbors {
        target_watched: target.is_watched,
        left_ids: stubs[left_start..index]
            .iter()
            .map(|stub| stub.id)
            .collect(),
        right_ids: stubs[index + 1..right_end]
            .iter()
            .map(|stub| stub.id)
            .collect(),
    }
}

fn watched_bounds(
    stubs: &[ItemStub],
    index: usize,
    predicate: impl Fn(&ItemStub) -> bool,
) -> (usize, usize) {
    let mut left = index;
    while left > 0 && stubs[left - 1].is_watched && predicate(&stubs[left - 1]) {
        left -= 1;
    }
    let mut right = index + 1;
    while right < stubs.len() && stubs[right].is_watched && predicate(&stubs[right]) {
        right += 1;
    }
    (left, right)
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
    if neighbors.target_watched {
        let eager = focus_param.is_some_and(|id| {
            id == item_id || neighbors.left_ids.contains(&id) || neighbors.right_ids.contains(&id)
        });
        if eager {
            ids.extend(neighbors.left_ids.iter().copied());
            ids.insert(item_id);
            ids.extend(neighbors.right_ids.iter().copied());
        }
    } else {
        ids.insert(item_id);
        for side in [&neighbors.left_ids, &neighbors.right_ids] {
            if focus_param.is_some_and(|id| side.contains(&id)) {
                ids.extend(side.iter().copied());
            }
        }
    }
    ids
}

fn build_side_run(
    item_ids: &[i64],
    focus_param: Option<i64>,
    items: &HashMap<i64, WatchlistItem>,
) -> Result<Option<WatchedRunItems>, ()> {
    if item_ids.is_empty() {
        Ok(None)
    } else {
        build_run(item_ids.to_vec(), focus_param, items)
            .map(Some)
            .ok_or(())
    }
}

fn build_run(
    item_ids: Vec<i64>,
    focus_param: Option<i64>,
    items: &HashMap<i64, WatchlistItem>,
) -> Option<WatchedRunItems> {
    let first_id = item_ids.first().copied().unwrap_or(0);
    let eager_items = if focus_param.is_some_and(|id| item_ids.contains(&id)) {
        Some(
            item_ids
                .iter()
                .map(|id| items.get(id).cloned())
                .collect::<Option<Vec<_>>>()?,
        )
    } else {
        None
    };
    Some(WatchedRunItems {
        first_id,
        item_ids,
        eager_items,
    })
}

fn stub_year(stub: &ItemStub) -> &str {
    display_year_str(stub.release_date.as_deref().unwrap_or(""))
}

/// Returns true when toggling `stubs[index]` in release+unwatched mode would create, remove,
/// merge, or split a top-level year group or cross-year watched span (requiring a full timeline
/// reload instead of a single-container OOB patch).
fn release_toggle_alters_year_groups(stubs: &[ItemStub], index: usize) -> bool {
    let target_year = stub_year(&stubs[index]);
    let (left, right) = watched_bounds(stubs, index, |_| true);
    let crosses_year = stubs[left..index]
        .iter()
        .chain(&stubs[index + 1..right])
        .any(|stub| stub_year(stub) != target_year);
    if crosses_year {
        return true;
    }
    let prev_same = left > 0 && stub_year(&stubs[left - 1]) == target_year;
    let next_same = right < stubs.len() && stub_year(&stubs[right]) == target_year;
    !(prev_same || next_same)
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
