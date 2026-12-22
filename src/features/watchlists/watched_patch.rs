use super::format::display_year_str;
use super::storage;
use super::timeline::MAX_INLINE_WATCHED_RUN_IDS;
use super::window::{self, SortKey};
use super::{ItemOrderMode, TimelineFilters, WatchlistItem, Watchlists, summary};
use crate::database::entities::watchlist_items::Column;
use sea_orm::{ColumnTrait, ConnectionTrait, DbErr, QueryFilter, QuerySelect, TransactionTrait};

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
    pub total_count: usize,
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

struct SideRun {
    first_id: i64,
    last_id: i64,
    total_count: usize,
    item_ids: Vec<i64>,
    eager_items: Option<Vec<WatchlistItem>>,
}

impl SideRun {
    fn into_run(self) -> WatchedRunItems {
        WatchedRunItems {
            first_id: self.first_id,
            total_count: self.total_count,
            item_ids: self.item_ids,
            eager_items: self.eager_items,
        }
    }
}

async fn load_side_run<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    mode: ItemOrderMode,
    normalized_query: &str,
    lower: Option<&SortKey>,
    upper: Option<&SortKey>,
    eager: bool,
) -> Result<Option<SideRun>, DbErr> {
    let total_count =
        window::count_watched_in_range(database, watchlist_id, mode, normalized_query, lower, upper).await? as usize;
    if total_count == 0 {
        return Ok(None);
    }
    if eager {
        let items = window::watched_range_ordered(
            watchlist_id,
            mode,
            normalized_query,
            lower,
            upper,
            sea_orm::sea_query::Order::Asc,
        )
        .all(database)
        .await?;
        let Some(first) = items.first() else {
            return Ok(None);
        };
        let last = &items[items.len() - 1];
        let item_ids = if items.len() <= MAX_INLINE_WATCHED_RUN_IDS {
            items.iter().map(|item| item.id).collect()
        } else if first.id == last.id {
            vec![first.id]
        } else {
            vec![first.id, last.id]
        };
        return Ok(Some(SideRun {
            first_id: first.id,
            last_id: last.id,
            total_count: items.len(),
            item_ids,
            eager_items: Some(items),
        }));
    }
    if total_count <= MAX_INLINE_WATCHED_RUN_IDS {
        let ids: Vec<i64> = window::watched_range_ordered(
            watchlist_id,
            mode,
            normalized_query,
            lower,
            upper,
            sea_orm::sea_query::Order::Asc,
        )
        .select_only()
        .column(Column::Id)
        .into_tuple()
        .all(database)
        .await?;
        let (Some(&first_id), Some(&last_id)) = (ids.first(), ids.last()) else {
            return Ok(None);
        };
        return Ok(Some(SideRun { first_id, last_id, total_count: ids.len(), item_ids: ids, eager_items: None }));
    }
    let first_id: Option<i64> = window::watched_range_ordered(
        watchlist_id,
        mode,
        normalized_query,
        lower,
        upper,
        sea_orm::sea_query::Order::Asc,
    )
    .select_only()
    .column(Column::Id)
    .limit(1)
    .into_tuple()
    .one(database)
    .await?;
    let last_id: Option<i64> = window::watched_range_ordered(
        watchlist_id,
        mode,
        normalized_query,
        lower,
        upper,
        sea_orm::sea_query::Order::Desc,
    )
    .select_only()
    .column(Column::Id)
    .limit(1)
    .into_tuple()
    .one(database)
    .await?;
    let (Some(first_id), Some(last_id)) = (first_id, last_id) else {
        return Ok(None);
    };
    let item_ids = if first_id == last_id { vec![first_id] } else { vec![first_id, last_id] };
    Ok(Some(SideRun { first_id, last_id, total_count, item_ids, eager_items: None }))
}

fn key_in_open_range(
    key: Option<&SortKey>,
    lower: Option<&SortKey>,
    upper: Option<&SortKey>,
    mode: ItemOrderMode,
) -> bool {
    key.is_some_and(|k| {
        lower.is_none_or(|lo| lo.cmp_in_mode(k, mode).is_lt()) && upper.is_none_or(|hi| k.cmp_in_mode(hi, mode).is_lt())
    })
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
        let counts =
            storage::counts_for(&transaction, &[watchlist_id]).await?.remove(&watchlist_id).unwrap_or_default();
        let target = storage::item_in_watchlist(&transaction, watchlist_id, item_id)
            .await?
            .filter(|item| item.matches_text(&normalized_query));
        let target_key = target.as_ref().map(SortKey::from_item);

        let new_up_next = mode
            .apply_order(window::base_filtered(watchlist_id, &normalized_query).filter(Column::IsWatched.eq(false)))
            .limit(1)
            .one(&transaction)
            .await?;
        let new_up_next_id = new_up_next.as_ref().map(|item| item.id);

        let unwatched_base =
            || window::base_filtered(watchlist_id, &normalized_query).filter(Column::IsWatched.eq(false));
        let next_unwatched_after_target = if let Some(ref target_sort_key) = target_key
            && (filters.unwatched
                || (changed && target.as_ref().is_some_and(|item| !item.is_watched) && new_up_next_id == Some(item_id)))
        {
            window::fetch_page_after(&transaction, unwatched_base, mode, Some(target_sort_key), 1)
                .await?
                .into_iter()
                .next()
        } else {
            None
        };

        let old_up_next = if !changed || target.is_none() {
            new_up_next.clone()
        } else if let (Some(target_item), Some(t_key)) = (&target, &target_key) {
            if target_item.is_watched {
                if new_up_next.as_ref().is_none_or(|up| t_key.cmp_in_mode(&SortKey::from_item(up), mode).is_lt()) {
                    Some(target_item.clone())
                } else {
                    new_up_next.clone()
                }
            } else if new_up_next_id == Some(item_id) {
                next_unwatched_after_target.clone()
            } else {
                new_up_next.clone()
            }
        } else {
            new_up_next.clone()
        };
        let old_up_next_id = old_up_next.as_ref().map(|item| item.id);
        let other_up_next = match (old_up_next_id, new_up_next_id) {
            (old, new) if old == new => None,
            (old, _) if old == Some(item_id) => new_up_next.clone(),
            (_, new) if new == Some(item_id) => old_up_next.clone(),
            _ => None,
        };

        let old_focus_item = match old_focus {
            Some(fid) if fid == item_id => target.clone(),
            Some(fid) => storage::item_in_watchlist(&transaction, watchlist_id, fid)
                .await?
                .filter(|item| item.matches_text(&normalized_query)),
            None => None,
        };
        let target_watched = target.as_ref().is_some_and(|item| item.is_watched);
        let focus_item = if filters.unwatched && target_watched && old_focus == Some(item_id) {
            None
        } else {
            old_focus_item.clone()
        };
        let focus_param = focus_item.as_ref().map(|item| item.id);
        let focus_key = focus_item.as_ref().map(SortKey::from_item);

        let first_item = if !filters.unwatched {
            mode.apply_order(window::base_filtered(watchlist_id, &normalized_query)).limit(1).one(&transaction).await?
        } else {
            None
        };
        let default_focused_item = new_up_next.clone().or_else(|| first_item.clone());
        let old_active_focus = old_focus_item.as_ref().or(old_up_next.as_ref()).or(first_item.as_ref());
        let new_active_focus = focus_item.as_ref().or(default_focused_item.as_ref());

        let mut rendered_article_ids = std::collections::HashSet::new();
        let edit = match (&target, &target_key) {
            (None, _) => PatchEdit::None,
            (Some(target_item), _) if !filters.unwatched => {
                rendered_article_ids.insert(target_item.id);
                PatchEdit::ReplaceRow(target_item.clone())
            }
            (Some(target_item), Some(t_key)) => {
                let prev_unwatched = window::find_prev_before(&transaction, unwatched_base, mode, t_key).await?;
                let lower = prev_unwatched.as_ref().map(SortKey::from_item);
                let upper = next_unwatched_after_target.as_ref().map(SortKey::from_item);

                if !custom_order {
                    let target_year = display_year_str(target_item.release_date.as_deref().unwrap_or(""));
                    let neighbor_same_year = prev_unwatched.as_ref().is_some_and(|item| {
                        display_year_str(item.release_date.as_deref().unwrap_or("")) == target_year
                    }) || next_unwatched_after_target.as_ref().is_some_and(|item| {
                        display_year_str(item.release_date.as_deref().unwrap_or("")) == target_year
                    });
                    if !neighbor_same_year {
                        transaction.commit().await?;
                        return Ok(Some(WatchedPatchSnapshot::FullReload));
                    }
                    let left_first_date: Option<Option<String>> = window::watched_range_ordered(
                        watchlist_id,
                        mode,
                        &normalized_query,
                        lower.as_ref(),
                        Some(t_key),
                        sea_orm::sea_query::Order::Asc,
                    )
                    .select_only()
                    .column(Column::ReleaseDate)
                    .limit(1)
                    .into_tuple()
                    .one(&transaction)
                    .await?;
                    let right_last_date: Option<Option<String>> = window::watched_range_ordered(
                        watchlist_id,
                        mode,
                        &normalized_query,
                        Some(t_key),
                        upper.as_ref(),
                        sea_orm::sea_query::Order::Desc,
                    )
                    .select_only()
                    .column(Column::ReleaseDate)
                    .limit(1)
                    .into_tuple()
                    .one(&transaction)
                    .await?;
                    let crosses = left_first_date
                        .is_some_and(|date| display_year_str(date.as_deref().unwrap_or("")) != target_year)
                        || right_last_date
                            .is_some_and(|date| display_year_str(date.as_deref().unwrap_or("")) != target_year);
                    if crosses {
                        transaction.commit().await?;
                        return Ok(Some(WatchedPatchSnapshot::FullReload));
                    }
                }

                let left_has_focus = key_in_open_range(focus_key.as_ref(), lower.as_ref(), Some(t_key), mode);
                let right_has_focus = key_in_open_range(focus_key.as_ref(), Some(t_key), upper.as_ref(), mode);
                if target_item.is_watched {
                    let eager = focus_param == Some(item_id) || left_has_focus || right_has_focus;
                    let left = load_side_run(
                        &transaction,
                        watchlist_id,
                        mode,
                        &normalized_query,
                        lower.as_ref(),
                        Some(t_key),
                        eager,
                    )
                    .await?;
                    let right = load_side_run(
                        &transaction,
                        watchlist_id,
                        mode,
                        &normalized_query,
                        Some(t_key),
                        upper.as_ref(),
                        eager,
                    )
                    .await?;
                    let total_count =
                        left.as_ref().map_or(0, |s| s.total_count) + 1 + right.as_ref().map_or(0, |s| s.total_count);
                    let first_id = left.as_ref().map_or(item_id, |s| s.first_id);
                    let last_id = right.as_ref().map_or(item_id, |s| s.last_id);
                    let item_ids = if total_count <= MAX_INLINE_WATCHED_RUN_IDS {
                        left.as_ref()
                            .into_iter()
                            .flat_map(|s| s.item_ids.iter().copied())
                            .chain(std::iter::once(item_id))
                            .chain(right.as_ref().into_iter().flat_map(|s| s.item_ids.iter().copied()))
                            .collect()
                    } else if first_id == last_id {
                        vec![first_id]
                    } else {
                        vec![first_id, last_id]
                    };
                    let eager_items = if eager {
                        let mut combined = Vec::with_capacity(total_count);
                        if let Some(left_side) = left.as_ref().and_then(|s| s.eager_items.as_ref()) {
                            combined.extend(left_side.iter().cloned());
                        }
                        combined.push(target_item.clone());
                        if let Some(right_side) = right.as_ref().and_then(|s| s.eager_items.as_ref()) {
                            combined.extend(right_side.iter().cloned());
                        }
                        for item in &combined {
                            rendered_article_ids.insert(item.id);
                        }
                        Some(combined)
                    } else {
                        None
                    };
                    let run = WatchedRunItems { first_id, total_count, item_ids, eager_items };
                    match (left.as_ref().map(|s| s.first_id), right.as_ref().map(|s| s.first_id)) {
                        (None, None) => PatchEdit::CollapseItemIntoRun { item_id, run },
                        (Some(_), None) => PatchEdit::MergeIntoPreviousRun { item_id, run },
                        (None, Some(next_first_id)) => PatchEdit::MergeIntoNextRun { item_id, next_first_id, run },
                        (Some(_), Some(next_first_id)) => PatchEdit::BridgeRuns { item_id, next_first_id, run },
                    }
                } else {
                    rendered_article_ids.insert(item_id);
                    let left = load_side_run(
                        &transaction,
                        watchlist_id,
                        mode,
                        &normalized_query,
                        lower.as_ref(),
                        Some(t_key),
                        left_has_focus,
                    )
                    .await?;
                    let right = load_side_run(
                        &transaction,
                        watchlist_id,
                        mode,
                        &normalized_query,
                        Some(t_key),
                        upper.as_ref(),
                        right_has_focus,
                    )
                    .await?;
                    for side in [&left, &right] {
                        if let Some(items) = side.as_ref().and_then(|s| s.eager_items.as_ref()) {
                            for item in items {
                                rendered_article_ids.insert(item.id);
                            }
                        }
                    }
                    let old_first_id = left.as_ref().map_or(item_id, |s| s.first_id);
                    PatchEdit::SplitRun {
                        old_first_id,
                        left: left.map(SideRun::into_run),
                        item: Box::new(target_item.clone()),
                        right: right.map(SideRun::into_run),
                    }
                }
            }
            (Some(_), None) => PatchEdit::None,
        };

        let other_up_next_id = other_up_next.as_ref().map(|item| item.id);
        let mut focus_pick_items = Vec::new();
        if filters.mode.is_reel() && old_active_focus.map(|i| i.id) != new_active_focus.map(|i| i.id) {
            for candidate in [old_active_focus, new_active_focus].into_iter().flatten() {
                if !rendered_article_ids.contains(&candidate.id)
                    && other_up_next_id != Some(candidate.id)
                    && (!filters.unwatched || !candidate.is_watched)
                    && focus_pick_items.iter().all(|item: &WatchlistItem| item.id != candidate.id)
                {
                    focus_pick_items.push(candidate.clone());
                }
            }
        }
        transaction.commit().await?;
        Ok(Some(WatchedPatchSnapshot::Surgical(Box::new(SurgicalWatchedSnapshot {
            watchlist_id,
            custom_order,
            total_items: counts.total_items,
            watched_items: counts.watched_items,
            progress: summary::progress(counts.total_items, counts.watched_items),
            edit,
            other_up_next,
            new_up_next_id,
            focus_param,
            focused_item: focus_item,
            default_focused_item,
            focus_pick_items,
        }))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_in_open_range_respects_release_and_custom_order() {
        let low = SortKey { id: 1, release_date: Some("2020-01-01".into()), custom_rank: Some(1) };
        let mid = SortKey { id: 2, release_date: Some("2020-06-01".into()), custom_rank: Some(2) };
        let high = SortKey { id: 3, release_date: Some("2021-01-01".into()), custom_rank: Some(3) };
        assert!(key_in_open_range(Some(&mid), Some(&low), Some(&high), ItemOrderMode::Release));
        assert!(!key_in_open_range(Some(&low), Some(&low), Some(&high), ItemOrderMode::Release));
        assert!(key_in_open_range(Some(&mid), Some(&low), Some(&high), ItemOrderMode::Custom));
        assert!(!key_in_open_range(Some(&high), Some(&low), Some(&high), ItemOrderMode::Custom));
    }
}
