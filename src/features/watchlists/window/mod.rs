mod gaps;
mod keyset;

pub(crate) use keyset::{
    SortKey, after_key, base_filtered, count_watched_in_range, fetch_page_after, find_prev_before,
    watched_range_ordered,
};

use super::format::display_year_str;
use super::storage::{self, ItemCounts};
use super::timeline::{CHUNK_SIZE, INITIAL_ROWS, WindowEntry};
use super::{ItemOrderMode, MediaType, WatchlistItem, WatchlistRecord};
use crate::database::entities::watchlist_items::Column;
use gaps::{SMALL_WATCHED_WINDOW_LIMIT, fill_large_watched_window, fill_small_watched_window};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, QueryFilter, QuerySelect,
    sea_query::{Expr, ExprTrait, Order},
};

pub(crate) struct TimelineWindow {
    pub watchlist: WatchlistRecord,
    pub counts: ItemCounts,
    pub entries: Vec<WindowEntry>,
    pub default_focused: Option<WatchlistItem>,
    pub focus_exists: bool,
    pub shared_episode_parent: Option<String>,
    pub continues_year: bool,
    pub next_after: Option<i64>,
}

pub(super) async fn fast_shared_episode_parent<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    normalized_query: &str,
) -> Result<Option<String>, DbErr> {
    let first_two: Vec<(MediaType, Option<String>)> = base_filtered(watchlist_id, normalized_query)
        .select_only()
        .columns([Column::MediaType, Column::ParentTitle])
        .limit(2)
        .into_tuple()
        .all(database)
        .await?;
    let Some((first_type, Some(first_parent))) = first_two.first() else {
        return Ok(None);
    };
    let Some((second_type, Some(second_parent))) = first_two.get(1) else {
        return Ok(None);
    };
    if *first_type != MediaType::Episode
        || *second_type != MediaType::Episode
        || first_parent.is_empty()
        || first_parent != second_parent
    {
        return Ok(None);
    }
    let mismatch = base_filtered(watchlist_id, normalized_query)
        .select_only()
        .column(Column::Id)
        .filter(
            Expr::col(Column::MediaType)
                .ne(MediaType::Episode.as_str())
                .or(Expr::col(Column::ParentTitle).is_null())
                .or(Expr::col(Column::ParentTitle).ne(first_parent.as_str())),
        )
        .limit(1)
        .into_tuple::<i64>()
        .one(database)
        .await?;
    Ok(mismatch.is_none().then(|| first_parent.clone()))
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn load_window_in<C: ConnectionTrait>(
    database: &C,
    watchlist: WatchlistRecord,
    counts: ItemCounts,
    normalized_query: &str,
    unwatched: bool,
    focus: Option<i64>,
    expanded_ids: &[i64],
    after_id: Option<i64>,
) -> Result<TimelineWindow, DbErr> {
    let watchlist_id = watchlist.id;
    let mode = watchlist.item_order_mode;
    let after_item = match after_id {
        Some(id) => match storage::item_in_watchlist(database, watchlist_id, id).await? {
            Some(item) if item.matches_text(normalized_query) => Some(item),
            _ => {
                return Ok(TimelineWindow {
                    watchlist,
                    counts,
                    entries: Vec::new(),
                    default_focused: None,
                    focus_exists: false,
                    shared_episode_parent: None,
                    continues_year: false,
                    next_after: None,
                });
            }
        },
        None => None,
    };
    let after_sort = after_item.as_ref().map(SortKey::from_item);
    let mut eager_lookup: Vec<i64> = expanded_ids.to_vec();
    if let Some(focus_id) = focus {
        eager_lookup.push(focus_id);
    }
    eager_lookup.sort_unstable();
    eager_lookup.dedup();
    let eager_items: Vec<WatchlistItem> = if eager_lookup.is_empty() {
        Vec::new()
    } else {
        storage::items_by_ids(database, watchlist_id, &eager_lookup)
            .await?
            .into_iter()
            .filter(|item| item.matches_text(normalized_query))
            .collect()
    };
    let focus_exists = focus.is_some_and(|id| eager_items.iter().any(|item| item.id == id));
    let eager_keys: Vec<SortKey> = eager_items
        .iter()
        .map(SortKey::from_item)
        .filter(|key| after_sort.as_ref().is_none_or(|after| after.cmp_in_mode(key, mode).is_lt()))
        .collect();
    let max_eager_key = eager_keys.iter().max_by(|left, right| left.cmp_in_mode(right, mode));
    let page_limit = if after_id.is_some() { CHUNK_SIZE } else { INITIAL_ROWS };

    let (entries, next_after) = if !unwatched {
        load_all_entries(database, watchlist_id, mode, normalized_query, after_sort.as_ref(), max_eager_key, page_limit)
            .await?
    } else {
        let known_total_watched = (after_id.is_none() && normalized_query.is_empty()).then_some(counts.watched_items);
        load_unwatched_entries(
            database,
            watchlist_id,
            mode,
            normalized_query,
            after_sort.as_ref(),
            &eager_keys,
            max_eager_key,
            page_limit,
            known_total_watched,
        )
        .await?
    };

    let continues_year = match (&after_item, entries.first()) {
        (Some(after_row), Some(first_entry)) => {
            let first_year = first_entry.first_year();
            compute_continues_year(database, watchlist_id, mode, normalized_query, unwatched, after_row, first_year)
                .await?
        }
        _ => false,
    };
    let default_focused = if after_id.is_none() && normalized_query.is_empty() && !unwatched {
        let first_unwatched = entries.iter().find_map(|entry| match entry {
            WindowEntry::Item(item) if !item.is_watched => Some(item.clone()),
            _ => None,
        });
        if first_unwatched.is_some() {
            first_unwatched
        } else {
            storage::default_focused_item(database, watchlist_id, mode, normalized_query, unwatched).await?
        }
    } else if after_id.is_none() && unwatched {
        entries.iter().find_map(|entry| match entry {
            WindowEntry::Item(item) if !item.is_watched => Some(item.clone()),
            _ => None,
        })
    } else {
        storage::default_focused_item(database, watchlist_id, mode, normalized_query, unwatched).await?
    };
    let shared_episode_parent = if after_id.is_none() {
        fast_shared_episode_parent(database, watchlist_id, normalized_query).await?
    } else {
        None
    };

    Ok(TimelineWindow {
        watchlist,
        counts,
        entries,
        default_focused,
        focus_exists,
        shared_episode_parent,
        continues_year,
        next_after,
    })
}

async fn load_all_entries<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    mode: ItemOrderMode,
    normalized_query: &str,
    after: Option<&SortKey>,
    max_eager: Option<&SortKey>,
    page_limit: usize,
) -> Result<(Vec<WindowEntry>, Option<i64>), DbErr> {
    let base = || base_filtered(watchlist_id, normalized_query);
    let mut items = fetch_page_after(database, base, mode, after, page_limit + 1).await?;
    if let Some(eager_key) = max_eager
        && items.len() > page_limit
        && SortKey::from_item(&items[page_limit]).cmp_in_mode(eager_key, mode).is_le()
    {
        let mut extended = mode.apply_order(base());
        if let Some(after_key_value) = after {
            extended = extended.filter(after_key(mode, after_key_value));
        }
        extended = extended.filter(after_key(mode, eager_key).not());
        items = extended.all(database).await?;
        let lookahead = fetch_page_after(database, base, mode, Some(eager_key), 1).await?;
        if let Some(extra) = lookahead.into_iter().next() {
            items.push(extra);
        }
    }
    let has_more = items.len() > page_limit
        && max_eager.is_none_or(|eager_key| {
            items.last().is_some_and(|last| SortKey::from_item(last).cmp_in_mode(eager_key, mode).is_gt())
        });
    if has_more {
        items.pop();
    }
    let next_after = has_more.then(|| items.last().map(|item| item.id)).flatten();
    Ok((items.into_iter().map(WindowEntry::Item).collect(), next_after))
}

#[allow(clippy::too_many_arguments)]
async fn load_unwatched_entries<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    mode: ItemOrderMode,
    normalized_query: &str,
    after: Option<&SortKey>,
    eager_keys: &[SortKey],
    max_eager: Option<&SortKey>,
    page_limit: usize,
    known_total_watched: Option<i64>,
) -> Result<(Vec<WindowEntry>, Option<i64>), DbErr> {
    let unwatched_base = || base_filtered(watchlist_id, normalized_query).filter(Column::IsWatched.eq(false));
    let mut unwatched = fetch_page_after(database, unwatched_base, mode, after, page_limit + 1).await?;
    let next_unwatched = if let Some(eager_key) = max_eager
        && unwatched.len() > page_limit
        && SortKey::from_item(&unwatched[page_limit]).cmp_in_mode(eager_key, mode).is_le()
    {
        let mut extended = mode.apply_order(unwatched_base());
        if let Some(after_key_value) = after {
            extended = extended.filter(after_key(mode, after_key_value));
        }
        unwatched = extended.filter(after_key(mode, eager_key).not()).all(database).await?;
        fetch_page_after(database, unwatched_base, mode, Some(eager_key), 1).await?.into_iter().next()
    } else if unwatched.len() > page_limit {
        unwatched.pop()
    } else {
        None
    };

    let upper_bound = next_unwatched.as_ref().map(SortKey::from_item);
    let mut all_before_first = false;
    let watched_total = if let Some(total_watched) = known_total_watched {
        if total_watched == 0 || total_watched <= SMALL_WATCHED_WINDOW_LIMIT || upper_bound.is_none() {
            total_watched
        } else if let Some(first_unwatched) = unwatched.first() {
            let first_key = SortKey::from_item(first_unwatched);
            let watched_base = || base_filtered(watchlist_id, normalized_query).filter(Column::IsWatched.eq(true));
            let any_after_first =
                fetch_page_after(database, watched_base, mode, Some(&first_key), 1).await?.into_iter().next();
            if any_after_first.is_none() {
                all_before_first = true;
                total_watched
            } else {
                count_watched_in_range(database, watchlist_id, mode, normalized_query, after, upper_bound.as_ref())
                    .await?
            }
        } else {
            total_watched
        }
    } else {
        count_watched_in_range(database, watchlist_id, mode, normalized_query, after, upper_bound.as_ref()).await?
    };

    let mut entries = Vec::with_capacity(unwatched.len() * 2 + 1);
    if watched_total == 0 {
        for item in unwatched {
            entries.push(WindowEntry::Item(item));
        }
    } else if watched_total <= SMALL_WATCHED_WINDOW_LIMIT {
        fill_small_watched_window(
            database,
            watchlist_id,
            mode,
            normalized_query,
            after,
            upper_bound.as_ref(),
            unwatched,
            eager_keys,
            &mut entries,
        )
        .await?;
    } else {
        fill_large_watched_window(
            database,
            watchlist_id,
            mode,
            normalized_query,
            after,
            upper_bound.as_ref(),
            watched_total,
            all_before_first,
            unwatched,
            eager_keys,
            &mut entries,
        )
        .await?;
    }

    let next_after = next_unwatched.as_ref().and_then(|_| entries.last().map(WindowEntry::last_id));
    Ok((entries, next_after))
}

async fn compute_continues_year<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    mode: ItemOrderMode,
    normalized_query: &str,
    unwatched: bool,
    after_item: &WatchlistItem,
    next_year: &str,
) -> Result<bool, DbErr> {
    if mode == ItemOrderMode::Custom {
        return Ok(false);
    }
    let after_year = display_year_str(after_item.release_date.as_deref().unwrap_or(""));
    if after_year != next_year {
        return Ok(false);
    }
    if !unwatched || !after_item.is_watched {
        return Ok(true);
    }
    let after_sort = SortKey::from_item(after_item);
    let unwatched_base = || base_filtered(watchlist_id, normalized_query).filter(Column::IsWatched.eq(false));
    let Some(prev) = find_prev_before(database, unwatched_base, mode, &after_sort).await? else {
        return Ok(false);
    };
    if display_year_str(prev.release_date.as_deref().unwrap_or("")) != next_year {
        return Ok(false);
    }
    let prev_sort = SortKey::from_item(&prev);
    let first_in_run: Option<Option<String>> =
        watched_range_ordered(watchlist_id, mode, normalized_query, Some(&prev_sort), Some(&after_sort), Order::Asc)
            .select_only()
            .column(Column::ReleaseDate)
            .limit(1)
            .into_tuple()
            .one(database)
            .await?;
    Ok(first_in_run.is_none_or(|date| display_year_str(date.as_deref().unwrap_or("")) == next_year))
}

pub(super) async fn load_watched_run_in<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    mode: ItemOrderMode,
    normalized_query: &str,
    start_item_id: i64,
) -> Result<(Vec<WatchlistItem>, Option<String>, Option<String>), DbErr> {
    let Some(target) = storage::item_in_watchlist(database, watchlist_id, start_item_id).await? else {
        return Ok((Vec::new(), None, None));
    };
    if !target.is_watched || !target.matches_text(normalized_query) {
        return Ok((Vec::new(), None, None));
    }
    let target_key = SortKey::from_item(&target);
    let unwatched_base = || base_filtered(watchlist_id, normalized_query).filter(Column::IsWatched.eq(false));
    let prev_unwatched = find_prev_before(database, unwatched_base, mode, &target_key).await?;
    let next_unwatched =
        fetch_page_after(database, unwatched_base, mode, Some(&target_key), 1).await?.into_iter().next();
    let lower = prev_unwatched.as_ref().map(SortKey::from_item);
    let upper = next_unwatched.as_ref().map(SortKey::from_item);
    let items = watched_range_ordered(watchlist_id, mode, normalized_query, lower.as_ref(), upper.as_ref(), Order::Asc)
        .all(database)
        .await?;
    let prev_year = prev_unwatched.map(|item| display_year_str(item.release_date.as_deref().unwrap_or("")).to_owned());
    let next_year = next_unwatched.map(|item| display_year_str(item.release_date.as_deref().unwrap_or("")).to_owned());
    Ok((items, prev_year, next_year))
}
