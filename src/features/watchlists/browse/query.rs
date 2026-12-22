use super::super::discovery::folded;
use super::super::format::format_count;
use super::super::snapshot::hydrate_with_counts;
use super::super::storage::ItemCounts;
use super::super::{
    WatchlistLifecycle, WatchlistRecord, Watchlists, contains_case_insensitive, hydrate, sync_dirty_stats,
};
use super::*;
use crate::database::entities::{watchlist_stats, watchlists};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, FromQueryResult, QueryFilter, TransactionTrait, sea_query::*,
};
use std::collections::HashMap;

struct BrowseTotals {
    watchlists: usize,
    items: i64,
    rotation: usize,
    completed: usize,
    empty: usize,
    paused: usize,
}

fn lifecycle_condition(lifecycle: WatchlistLifecycle) -> SimpleExpr {
    let total =
        Func::coalesce([Expr::col((watchlist_stats::Entity, watchlist_stats::Column::TotalItems)), Expr::val(0_i64)]);
    let watched =
        Func::coalesce([Expr::col((watchlist_stats::Entity, watchlist_stats::Column::WatchedItems)), Expr::val(0_i64)]);
    let paused = Expr::col((watchlists::Entity, watchlists::Column::PausedAt));
    match lifecycle {
        WatchlistLifecycle::Empty => Expr::expr(total).eq(0_i64),
        WatchlistLifecycle::Completed => Expr::expr(total.clone()).gt(0_i64).and(Expr::expr(watched).eq(total)),
        WatchlistLifecycle::Paused => {
            Expr::expr(total.clone()).gt(0_i64).and(Expr::expr(watched).lt(total)).and(paused.is_not_null())
        }
        WatchlistLifecycle::Rotation => {
            Expr::expr(total.clone()).gt(0_i64).and(Expr::expr(watched).lt(total)).and(paused.is_null())
        }
    }
}

fn after_keyset_condition(after: &BrowseKeyset) -> SimpleExpr {
    let last_watched = Expr::col((watchlists::Entity, watchlists::Column::LastWatchedAt));
    let created = Expr::col((watchlists::Entity, watchlists::Column::CreatedAt));
    let id = Expr::col((watchlists::Entity, watchlists::Column::Id));
    let created_or_id =
        created.clone().gt(after.created_at.as_str()).or(created.eq(after.created_at.as_str()).and(id.gt(after.id)));
    match after.last_watched_at.as_deref() {
        None => last_watched.clone().is_not_null().or(last_watched.is_null().and(created_or_id)),
        Some(stamp) => last_watched.clone().gt(stamp).or(last_watched.eq(stamp).and(created_or_id)),
    }
}

async fn load_totals(database: &impl ConnectionTrait) -> Result<BrowseTotals, DbErr> {
    let total_expr =
        Func::coalesce([Expr::col((watchlist_stats::Entity, watchlist_stats::Column::TotalItems)), Expr::val(0_i64)]);
    let count_when = |lifecycle: WatchlistLifecycle| {
        Func::coalesce([
            Expr::from(Func::sum(Expr::case(lifecycle_condition(lifecycle), 1_i64).finally(0_i64))),
            Expr::val(0_i64),
        ])
    };
    let select = Query::select()
        .expr(Func::count(Expr::col((watchlists::Entity, watchlists::Column::Id))))
        .expr(Func::coalesce([Expr::from(Func::sum(total_expr)), Expr::val(0_i64)]))
        .expr(count_when(WatchlistLifecycle::Rotation))
        .expr(count_when(WatchlistLifecycle::Completed))
        .expr(count_when(WatchlistLifecycle::Empty))
        .expr(count_when(WatchlistLifecycle::Paused))
        .from(watchlists::Entity)
        .left_join(
            watchlist_stats::Entity,
            Expr::col((watchlist_stats::Entity, watchlist_stats::Column::WatchlistId))
                .equals((watchlists::Entity, watchlists::Column::Id)),
        )
        .to_owned();
    let Some(row) = database.query_one(&select).await? else {
        return Ok(BrowseTotals { watchlists: 0, items: 0, rotation: 0, completed: 0, empty: 0, paused: 0 });
    };
    Ok(BrowseTotals {
        watchlists: row.try_get_by_index::<i64>(0)? as usize,
        items: row.try_get_by_index::<i64>(1)?,
        rotation: row.try_get_by_index::<i64>(2)? as usize,
        completed: row.try_get_by_index::<i64>(3)? as usize,
        empty: row.try_get_by_index::<i64>(4)? as usize,
        paused: row.try_get_by_index::<i64>(5)? as usize,
    })
}

async fn load_lifecycle_records(
    database: &impl ConnectionTrait,
    lifecycle: WatchlistLifecycle,
    after: Option<&BrowseKeyset>,
    limit: Option<usize>,
) -> Result<(Vec<WatchlistRecord>, HashMap<i64, ItemCounts>), DbErr> {
    let mut query = Query::select();
    query
        .expr(Expr::col((watchlists::Entity, Asterisk)))
        .expr_as(
            Func::coalesce([
                Expr::col((watchlist_stats::Entity, watchlist_stats::Column::TotalItems)),
                Expr::val(0_i64),
            ]),
            Alias::new("stats_total_items"),
        )
        .expr_as(
            Func::coalesce([
                Expr::col((watchlist_stats::Entity, watchlist_stats::Column::WatchedItems)),
                Expr::val(0_i64),
            ]),
            Alias::new("stats_watched_items"),
        )
        .from(watchlists::Entity)
        .left_join(
            watchlist_stats::Entity,
            Expr::col((watchlist_stats::Entity, watchlist_stats::Column::WatchlistId))
                .equals((watchlists::Entity, watchlists::Column::Id)),
        )
        .and_where(lifecycle_condition(lifecycle))
        .order_by((watchlists::Entity, watchlists::Column::LastWatchedAt), Order::Asc)
        .order_by((watchlists::Entity, watchlists::Column::CreatedAt), Order::Asc)
        .order_by((watchlists::Entity, watchlists::Column::Id), Order::Asc);
    if let Some(after) = after {
        query.and_where(after_keyset_condition(after));
    }
    if let Some(limit) = limit {
        query.limit(limit as u64);
    }
    let rows = database.query_all(&query).await?;
    let mut records = Vec::with_capacity(rows.len());
    let mut counts = HashMap::with_capacity(rows.len());
    for row in rows {
        let record = WatchlistRecord::from_query_result(&row, "")?;
        let total_items: i64 = row.try_get("", "stats_total_items")?;
        let watched_items: i64 = row.try_get("", "stats_watched_items")?;
        counts.insert(record.id, ItemCounts { total_items, watched_items });
        records.push(record);
    }
    Ok((records, counts))
}

fn matches_folded(name: &str, needle: &str) -> bool {
    if name.is_ascii() && needle.is_ascii() {
        contains_case_insensitive(name, needle)
    } else {
        folded(name).contains(needle)
    }
}

pub(super) async fn load(lists: &Watchlists, filters: &BrowseFilters) -> Result<BrowseView, BrowseLoadError> {
    let query = filters.query.trim().to_owned();
    let search = (!query.is_empty()).then(|| folded(&query));
    let after = filters.cursor.as_deref().map(|cursor| decode(cursor, search.as_deref())).transpose()?;
    let limit = if after.is_some() {
        PAGE_SIZE
    } else {
        filters.loaded.map_or(PAGE_SIZE, |count| count.clamp(PAGE_SIZE, MAX_LOADED_WATERMARK))
    };
    let cursor = if filters.append { String::new() } else { filters.cursor.clone().unwrap_or_default() };
    let prioritize_covers = after.is_none();

    sync_dirty_stats(&lists.0).await?;
    let transaction = lists.0.begin().await?;
    let totals_data = load_totals(&transaction).await?;
    let totals = format!(
        "{} watchlist{}, {} item{}",
        format_count(totals_data.watchlists),
        if totals_data.watchlists == 1 { "" } else { "s" },
        format_count(totals_data.items),
        if totals_data.items == 1 { "" } else { "s" }
    );
    let make_section = |title, key, collapsible, create_tile, card_count, cards| BrowseSection {
        title,
        key,
        collapsible,
        create_tile,
        card_count,
        cards,
    };

    if let Some(needle) = search {
        let index_query = Query::select()
            .columns([
                watchlists::Column::Id,
                watchlists::Column::Name,
                watchlists::Column::LastWatchedAt,
                watchlists::Column::CreatedAt,
            ])
            .from(watchlists::Entity)
            .order_by(watchlists::Column::LastWatchedAt, Order::Asc)
            .order_by(watchlists::Column::CreatedAt, Order::Asc)
            .order_by(watchlists::Column::Id, Order::Asc)
            .to_owned();
        let rows = transaction.query_all(&index_query).await?;
        let mut total_matches = 0_usize;
        let mut page_ids = Vec::with_capacity(limit);
        let mut last_keyset: Option<BrowseKeyset> = None;
        let mut has_more = false;
        for row in rows {
            let name: String = row.try_get_by_index(1)?;
            if !matches_folded(&name, &needle) {
                continue;
            }
            total_matches += 1;
            let id: i64 = row.try_get_by_index(0)?;
            let last_watched_at: Option<String> = row.try_get_by_index(2)?;
            let created_at: String = row.try_get_by_index(3)?;
            if let Some(cursor_key) = &after
                && (&cursor_key.last_watched_at, &cursor_key.created_at, cursor_key.id)
                    >= (&last_watched_at, &created_at, id)
            {
                continue;
            }
            if page_ids.len() < limit {
                page_ids.push(id);
                last_keyset = Some(BrowseKeyset { last_watched_at, created_at, id });
            } else {
                has_more = true;
            }
        }
        let summaries = if page_ids.is_empty() {
            Vec::new()
        } else {
            let headers = watchlists::Entity::find()
                .filter(watchlists::Column::Id.is_in(page_ids.iter().copied()))
                .all(&transaction)
                .await?;
            hydrate(&transaction, headers, &page_ids).await?
        };
        transaction.commit().await?;
        let mut cards: Vec<_> = summaries.iter().map(|summary| browse_card(summary, &query, &cursor)).collect();
        if prioritize_covers {
            mark_priority_covers(&mut cards);
        }
        let search_key = Some(needle);
        let next_cursor =
            has_more.then(|| last_keyset.as_ref().map(|next| encode(next, &search_key))).flatten().transpose()?;
        let sections = (!cards.is_empty())
            .then(|| make_section(None, "", false, true, total_matches, cards))
            .into_iter()
            .collect();
        let summary = format!(
            "{} of {} watchlist{}",
            format_count(total_matches),
            format_count(totals_data.watchlists),
            if totals_data.watchlists == 1 { "" } else { "s" }
        );
        return Ok(BrowseView {
            query,
            heading: "Search results",
            summary,
            totals,
            sections,
            next_cursor,
            empty_message: (total_matches == 0).then_some("No watchlists match your search."),
            mode: BrowseMode::Search,
        });
    }

    let (mut records, counts) =
        load_lifecycle_records(&transaction, WatchlistLifecycle::Rotation, after.as_ref(), Some(limit + 1)).await?;
    let has_more = records.len() > limit;
    records.truncate(limit);
    let next_cursor = has_more
        .then(|| records.last().map(|record| encode(&BrowseKeyset::from_record(record), &None)))
        .flatten()
        .transpose()?;
    let card_ids: Vec<i64> = records.iter().map(|record| record.id).collect();
    let summaries = hydrate_with_counts(&transaction, records, &counts, &card_ids).await?;
    transaction.commit().await?;
    let mut cards: Vec<_> = summaries.iter().map(|summary| browse_card(summary, "", &cursor)).collect();
    if prioritize_covers {
        mark_priority_covers(&mut cards);
    }
    let mut sections = vec![make_section(Some("Watchlists"), "", false, true, totals_data.rotation, cards)];
    for (title, key, card_count) in [
        ("Completed", WatchlistLifecycle::COMPLETED, totals_data.completed),
        ("Empty", WatchlistLifecycle::EMPTY, totals_data.empty),
        ("Paused", WatchlistLifecycle::PAUSED, totals_data.paused),
    ] {
        if card_count > 0 {
            sections.push(make_section(Some(title), key, true, false, card_count, Vec::new()));
        }
    }
    Ok(BrowseView {
        query: String::new(),
        heading: "Watchlists",
        summary: String::new(),
        totals,
        sections,
        next_cursor,
        empty_message: (totals_data.watchlists == 0).then_some("No watchlists yet."),
        mode: BrowseMode::Home,
    })
}

pub(super) async fn load_section(
    lists: &Watchlists,
    section_key: &str,
    cursor: Option<&str>,
) -> Result<Option<(Vec<BrowseCard>, Option<String>)>, BrowseLoadError> {
    let Some(lifecycle) = WatchlistLifecycle::from_section_key(section_key) else {
        return Ok(None);
    };
    let after = match cursor.map(str::trim).filter(|value| !value.is_empty()) {
        Some(raw) => Some(decode(raw, None)?),
        None => None,
    };
    sync_dirty_stats(&lists.0).await?;
    let transaction = lists.0.begin().await?;
    let (mut records, counts) =
        load_lifecycle_records(&transaction, lifecycle, after.as_ref(), Some(PAGE_SIZE + 1)).await?;
    let has_more = records.len() > PAGE_SIZE;
    records.truncate(PAGE_SIZE);
    let next_cursor = has_more
        .then(|| records.last().map(|record| encode(&BrowseKeyset::from_record(record), &None)))
        .flatten()
        .transpose()?;
    let ids: Vec<i64> = records.iter().map(|record| record.id).collect();
    let summaries = hydrate_with_counts(&transaction, records, &counts, &ids).await?;
    transaction.commit().await?;
    Ok(Some((summaries.iter().map(|summary| browse_card(summary, "", "")).collect(), next_cursor)))
}
