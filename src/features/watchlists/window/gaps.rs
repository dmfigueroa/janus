use super::super::format::display_year_str;
use super::super::storage;
use super::super::timeline::{CollapsedRunSummary, MAX_INLINE_WATCHED_RUN_IDS, WindowEntry};
use super::super::{ItemOrderMode, WatchlistItem};
use super::keyset::{SortKey, count_distinct_years_skip_scan, count_watched_in_range, watched_range_ordered};
use crate::database::entities::watchlist_items::Column;
use sea_orm::{ConnectionTrait, DbErr, QuerySelect, sea_query::Order};
use std::collections::{HashMap, HashSet};

pub(super) const SMALL_WATCHED_WINDOW_LIMIT: i64 = 4_096;

#[allow(clippy::too_many_arguments)]
pub(super) async fn fill_small_watched_window<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    mode: ItemOrderMode,
    normalized_query: &str,
    after: Option<&SortKey>,
    upper: Option<&SortKey>,
    unwatched: Vec<WatchlistItem>,
    eager_keys: &[SortKey],
    entries: &mut Vec<WindowEntry>,
) -> Result<(), DbErr> {
    let watched_stubs: Vec<(i64, String, Option<String>, Option<i64>)> =
        watched_range_ordered(watchlist_id, mode, normalized_query, after, upper, Order::Asc)
            .select_only()
            .columns([Column::Id, Column::Title, Column::ReleaseDate, Column::CustomRank])
            .into_tuple()
            .all(database)
            .await?;
    let eager_set: HashSet<i64> = eager_keys.iter().map(|key| key.id).collect();
    let mut cursor = 0_usize;
    let push_gap = |slice: &[(i64, String, Option<String>, Option<i64>)]| -> Option<CollapsedRunSummary> {
        (!slice.is_empty()).then(|| summary_from_stub_slice(slice))
    };
    let mut eager_gap_indices: Vec<(usize, Vec<i64>)> = Vec::new();
    for item in unwatched {
        let item_key = SortKey::from_item(&item);
        let start = cursor;
        while cursor < watched_stubs.len() {
            let (id, _, ref release_date, custom_rank) = watched_stubs[cursor];
            let stub_key = SortKey { id, release_date: release_date.clone(), custom_rank };
            if stub_key.cmp_in_mode(&item_key, mode).is_lt() {
                cursor += 1;
            } else {
                break;
            }
        }
        if let Some(summary) = push_gap(&watched_stubs[start..cursor]) {
            if watched_stubs[start..cursor].iter().any(|(id, ..)| eager_set.contains(id)) {
                eager_gap_indices
                    .push((entries.len(), watched_stubs[start..cursor].iter().map(|(id, ..)| *id).collect()));
            }
            entries.push(WindowEntry::CollapsedRun(summary));
        }
        entries.push(WindowEntry::Item(item));
    }
    if let Some(summary) = push_gap(&watched_stubs[cursor..]) {
        if watched_stubs[cursor..].iter().any(|(id, ..)| eager_set.contains(id)) {
            eager_gap_indices.push((entries.len(), watched_stubs[cursor..].iter().map(|(id, ..)| *id).collect()));
        }
        entries.push(WindowEntry::CollapsedRun(summary));
    }
    if !eager_gap_indices.is_empty() {
        let all_eager_ids: Vec<i64> = eager_gap_indices.iter().flat_map(|(_, ids)| ids.iter().copied()).collect();
        let fetched = storage::items_by_ids(database, watchlist_id, &all_eager_ids).await?;
        let mut by_id: HashMap<i64, WatchlistItem> = fetched.into_iter().map(|item| (item.id, item)).collect();
        for (entry_index, ids) in eager_gap_indices {
            if let Some(WindowEntry::CollapsedRun(run)) = entries.get_mut(entry_index) {
                run.eager_items = Some(ids.iter().filter_map(|id| by_id.remove(id)).collect());
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn fill_large_watched_window<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    mode: ItemOrderMode,
    normalized_query: &str,
    after: Option<&SortKey>,
    upper: Option<&SortKey>,
    watched_total: i64,
    all_before_first: bool,
    unwatched: Vec<WatchlistItem>,
    eager_keys: &[SortKey],
    entries: &mut Vec<WindowEntry>,
) -> Result<(), DbErr> {
    if let Some(first_unwatched) = unwatched.first() {
        let first_key = SortKey::from_item(first_unwatched);
        let trailing_watched = if all_before_first {
            0
        } else {
            count_watched_in_range(database, watchlist_id, mode, normalized_query, Some(&first_key), upper).await?
        };
        let known_gap0 = (watched_total - trailing_watched).max(0) as usize;
        if let Some(run) = summarize_watched_gap(
            database,
            watchlist_id,
            mode,
            normalized_query,
            after,
            Some(&first_key),
            eager_keys,
            Some(known_gap0),
        )
        .await?
        {
            entries.push(WindowEntry::CollapsedRun(run));
        }
        let mut iter = unwatched.into_iter();
        if let Some(first_item) = iter.next() {
            entries.push(WindowEntry::Item(first_item));
        }
        let rest: Vec<WatchlistItem> = iter.collect();
        if trailing_watched == 0 {
            entries.extend(rest.into_iter().map(WindowEntry::Item));
            return Ok(());
        }
        if trailing_watched <= SMALL_WATCHED_WINDOW_LIMIT {
            return fill_small_watched_window(
                database,
                watchlist_id,
                mode,
                normalized_query,
                Some(&first_key),
                upper,
                rest,
                eager_keys,
                entries,
            )
            .await;
        }
        let keys: Vec<SortKey> = rest.iter().map(SortKey::from_item).collect();
        let gap_count = rest.len() + 1;
        let mut rest_iter = rest.into_iter();
        for index in 0..gap_count {
            let lower = if index == 0 { Some(&first_key) } else { Some(&keys[index - 1]) };
            let hi = if index < keys.len() { Some(&keys[index]) } else { upper };
            if let Some(run) =
                summarize_watched_gap(database, watchlist_id, mode, normalized_query, lower, hi, eager_keys, None)
                    .await?
            {
                entries.push(WindowEntry::CollapsedRun(run));
            }
            if let Some(item) = rest_iter.next() {
                entries.push(WindowEntry::Item(item));
            }
        }
        return Ok(());
    }
    if let Some(run) = summarize_watched_gap(
        database,
        watchlist_id,
        mode,
        normalized_query,
        after,
        upper,
        eager_keys,
        Some(watched_total.max(0) as usize),
    )
    .await?
    {
        entries.push(WindowEntry::CollapsedRun(run));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn summarize_watched_gap<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    mode: ItemOrderMode,
    normalized_query: &str,
    lower: Option<&SortKey>,
    upper: Option<&SortKey>,
    eager_keys: &[SortKey],
    known_total: Option<usize>,
) -> Result<Option<CollapsedRunSummary>, DbErr> {
    if mode == ItemOrderMode::Custom
        && let (Some(lower_key), Some(upper_key)) = (lower, upper)
        && let (Some(lower_rank), Some(upper_rank)) = (lower_key.custom_rank, upper_key.custom_rank)
        && upper_rank == lower_rank + 1
    {
        return Ok(None);
    }
    let total_count = match known_total {
        Some(count) => count,
        None => count_watched_in_range(database, watchlist_id, mode, normalized_query, lower, upper).await? as usize,
    };
    if total_count == 0 {
        return Ok(None);
    }
    let is_eager = eager_keys.iter().any(|key| {
        lower.is_none_or(|lower_key| lower_key.cmp_in_mode(key, mode).is_lt())
            && upper.is_none_or(|upper_key| key.cmp_in_mode(upper_key, mode).is_lt())
    });
    if is_eager {
        let items =
            watched_range_ordered(watchlist_id, mode, normalized_query, lower, upper, Order::Asc).all(database).await?;
        return Ok((!items.is_empty()).then(|| summary_from_full_items(items)));
    }
    if total_count <= MAX_INLINE_WATCHED_RUN_IDS {
        let stubs: Vec<(i64, String, Option<String>, Option<i64>)> =
            watched_range_ordered(watchlist_id, mode, normalized_query, lower, upper, Order::Asc)
                .select_only()
                .columns([Column::Id, Column::Title, Column::ReleaseDate, Column::CustomRank])
                .into_tuple()
                .all(database)
                .await?;
        return Ok((!stubs.is_empty()).then(|| summary_from_stub_slice(&stubs)));
    }
    let first: Option<(i64, String, Option<String>)> =
        watched_range_ordered(watchlist_id, mode, normalized_query, lower, upper, Order::Asc)
            .select_only()
            .columns([Column::Id, Column::Title, Column::ReleaseDate])
            .limit(1)
            .into_tuple()
            .one(database)
            .await?;
    let last: Option<(i64, String, Option<String>)> =
        watched_range_ordered(watchlist_id, mode, normalized_query, lower, upper, Order::Desc)
            .select_only()
            .columns([Column::Id, Column::Title, Column::ReleaseDate])
            .limit(1)
            .into_tuple()
            .one(database)
            .await?;
    let (Some((first_id, first_title, first_date)), Some((last_id, last_title, last_date))) = (first, last) else {
        return Ok(None);
    };
    let first_year = display_year_str(first_date.as_deref().unwrap_or("")).to_owned();
    let last_year = display_year_str(last_date.as_deref().unwrap_or("")).to_owned();
    let year_count = if mode == ItemOrderMode::Custom || first_year == last_year {
        1
    } else {
        count_distinct_years_skip_scan(database, watchlist_id, normalized_query, lower, upper).await?
    };
    let item_ids = if first_id == last_id { vec![first_id] } else { vec![first_id, last_id] };
    Ok(Some(CollapsedRunSummary {
        first_id,
        last_id,
        total_count,
        item_ids,
        first_title,
        last_title,
        first_year,
        last_year,
        year_count,
        eager_items: None,
    }))
}

fn summary_from_stub_slice(stubs: &[(i64, String, Option<String>, Option<i64>)]) -> CollapsedRunSummary {
    let first = &stubs[0];
    let last = &stubs[stubs.len() - 1];
    let total_count = stubs.len();
    let item_ids = if total_count <= MAX_INLINE_WATCHED_RUN_IDS {
        stubs.iter().map(|(id, ..)| *id).collect()
    } else {
        vec![first.0, last.0]
    };
    let mut years = Vec::new();
    for (_, _, date, _) in stubs {
        let year = display_year_str(date.as_deref().unwrap_or(""));
        if !years.contains(&year) {
            years.push(year);
        }
    }
    CollapsedRunSummary {
        first_id: first.0,
        last_id: last.0,
        total_count,
        item_ids,
        first_title: first.1.clone(),
        last_title: last.1.clone(),
        first_year: display_year_str(first.2.as_deref().unwrap_or("")).to_owned(),
        last_year: display_year_str(last.2.as_deref().unwrap_or("")).to_owned(),
        year_count: years.len(),
        eager_items: None,
    }
}

fn summary_from_full_items(items: Vec<WatchlistItem>) -> CollapsedRunSummary {
    let first = &items[0];
    let last = &items[items.len() - 1];
    let total_count = items.len();
    let item_ids = if total_count <= MAX_INLINE_WATCHED_RUN_IDS {
        items.iter().map(|item| item.id).collect()
    } else {
        vec![first.id, last.id]
    };
    let mut years = Vec::new();
    for item in &items {
        let year = display_year_str(item.release_date.as_deref().unwrap_or(""));
        if !years.contains(&year) {
            years.push(year);
        }
    }
    CollapsedRunSummary {
        first_id: first.id,
        last_id: last.id,
        total_count,
        item_ids,
        first_title: first.title.clone(),
        last_title: last.title.clone(),
        first_year: display_year_str(first.release_date.as_deref().unwrap_or("")).to_owned(),
        last_year: display_year_str(last.release_date.as_deref().unwrap_or("")).to_owned(),
        year_count: years.len(),
        eager_items: Some(items),
    }
}
