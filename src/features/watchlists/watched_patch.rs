mod plan;

use sea_orm::{DbErr, TransactionTrait};
use std::collections::HashMap;

use super::storage;
use super::{ItemOrderMode, TimelineFilters, WatchlistItem, Watchlists, summary};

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
    CollapseItemIntoRun {
        item_id: i64,
        run: R,
    },
    MergeIntoPreviousRun {
        item_id: i64,
        run: R,
    },
    MergeIntoNextRun {
        item_id: i64,
        next_first_id: i64,
        run: R,
    },
    BridgeRuns {
        item_id: i64,
        next_first_id: i64,
        run: R,
    },
    SplitRun {
        old_first_id: i64,
        left: Option<R>,
        item: Box<I>,
        right: Option<R>,
    },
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
            Self::CollapseItemIntoRun { item_id, run } => PatchEdit::CollapseItemIntoRun {
                item_id: *item_id,
                run: map_run(run),
            },
            Self::MergeIntoPreviousRun { item_id, run } => PatchEdit::MergeIntoPreviousRun {
                item_id: *item_id,
                run: map_run(run),
            },
            Self::MergeIntoNextRun {
                item_id,
                next_first_id,
                run,
            } => PatchEdit::MergeIntoNextRun {
                item_id: *item_id,
                next_first_id: *next_first_id,
                run: map_run(run),
            },
            Self::BridgeRuns {
                item_id,
                next_first_id,
                run,
            } => PatchEdit::BridgeRuns {
                item_id: *item_id,
                next_first_id: *next_first_id,
                run: map_run(run),
            },
            Self::SplitRun {
                old_first_id,
                left,
                item,
                right,
            } => PatchEdit::SplitRun {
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
        let stubs =
            storage::item_stubs(&transaction, watchlist_id, mode, &normalized_query).await?;
        let counts = if normalized_query.is_empty() {
            storage::ItemCounts {
                total_items: stubs.len() as i64,
                watched_items: stubs.iter().filter(|stub| stub.is_watched).count() as i64,
            }
        } else {
            storage::counts_for(&transaction, &[watchlist_id])
                .await?
                .remove(&watchlist_id)
                .unwrap_or_default()
        };
        let Some(planned) =
            plan::plan_watched_patch(&stubs, item_id, custom_order, filters, old_focus, changed)
        else {
            transaction.commit().await?;
            return Ok(Some(WatchedPatchSnapshot::FullReload));
        };
        let fetched =
            storage::items_by_ids(&transaction, watchlist_id, &planned.needed_ids()).await?;
        transaction.commit().await?;
        let items: HashMap<i64, WatchlistItem> =
            fetched.into_iter().map(|item| (item.id, item)).collect();
        let Some(edit) = plan::build_edit(&planned, &items) else {
            return Ok(Some(WatchedPatchSnapshot::FullReload));
        };
        let get = |id: Option<i64>| id.and_then(|item_id| items.get(&item_id).cloned());
        Ok(Some(WatchedPatchSnapshot::Surgical(Box::new(
            SurgicalWatchedSnapshot {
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
                focus_pick_items: planned
                    .focus_pick_ids
                    .into_iter()
                    .filter_map(|id| items.get(&id).cloned())
                    .collect(),
            },
        ))))
    }
}

pub(super) fn release_toggle_alters_year_groups(stubs: &[storage::ItemStub], index: usize) -> bool {
    let target_year = plan::stub_year(&stubs[index]);
    let left = (0..index)
        .rev()
        .take_while(|&cursor| stubs[cursor].is_watched)
        .last()
        .unwrap_or(index);
    let right = (index + 1..stubs.len())
        .take_while(|&cursor| stubs[cursor].is_watched)
        .last()
        .map_or(index + 1, |cursor| cursor + 1);
    let crosses_year = stubs[left..index]
        .iter()
        .chain(&stubs[index + 1..right])
        .any(|stub| plan::stub_year(stub) != target_year);
    crosses_year
        || !(left > 0 && plan::stub_year(&stubs[left - 1]) == target_year
            || right < stubs.len() && plan::stub_year(&stubs[right]) == target_year)
}
