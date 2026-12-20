use std::collections::HashMap;

use super::super::discovery::folded;
use super::super::format::format_count;
use super::super::storage::ItemCounts;
use super::super::{WatchlistLifecycle, WatchlistRecord, WatchlistSummary};
use super::{
    BrowseError, BrowseFilters, BrowseKeyset, BrowseMode, BrowseSection, BrowseView,
    MAX_LOADED_WATERMARK, PAGE_SIZE, browse_card, decode, encode, mark_priority_covers,
};

struct BrowseRow<'a> {
    record: &'a WatchlistRecord,
    total_items: i64,
    watched_items: i64,
}

impl BrowseRow<'_> {
    fn lifecycle(&self) -> WatchlistLifecycle {
        WatchlistLifecycle::classify(
            self.total_items,
            self.watched_items,
            self.record.is_paused(),
        )
    }
}

pub(super) struct PlannedBrowse {
    pub(super) card_ids: Vec<i64>,
    cursor: String,
    prioritize_covers: bool,
    pub(super) view: BrowseView,
}

impl PlannedBrowse {
    pub(super) fn finish(mut self, summaries: &[WatchlistSummary]) -> BrowseView {
        let by_id: HashMap<i64, &WatchlistSummary> = summaries
            .iter()
            .map(|summary| (summary.watchlist.id, summary))
            .collect();
        let mut cards: Vec<_> = self
            .card_ids
            .iter()
            .filter_map(|id| by_id.get(id).copied())
            .map(|summary| browse_card(summary, &self.view.query, &self.cursor))
            .collect();
        if self.prioritize_covers {
            mark_priority_covers(&mut cards);
        }
        if let Some(primary) = self
            .view
            .sections
            .iter_mut()
            .find(|section| !section.collapsible)
        {
            primary.cards = cards;
        }
        self.view
    }
}

pub(super) fn from_summaries(
    summaries: &[WatchlistSummary],
    filters: &BrowseFilters,
) -> Result<BrowseView, BrowseError> {
    let rows: Vec<_> = summaries
        .iter()
        .map(|summary| BrowseRow {
            record: &summary.watchlist,
            total_items: summary.stats.total_items,
            watched_items: summary.stats.watched_items,
        })
        .collect();
    Ok(plan(&rows, filters)?.finish(summaries))
}

pub(super) fn from_records(
    headers: &[WatchlistRecord],
    counts: &HashMap<i64, ItemCounts>,
    filters: &BrowseFilters,
) -> Result<PlannedBrowse, BrowseError> {
    let rows: Vec<_> = headers
        .iter()
        .map(|record| {
            let item_counts = counts.get(&record.id).copied().unwrap_or_default();
            BrowseRow {
                record,
                total_items: item_counts.total_items,
                watched_items: item_counts.watched_items,
            }
        })
        .collect();
    plan(&rows, filters)
}

fn plan(rows: &[BrowseRow<'_>], filters: &BrowseFilters) -> Result<PlannedBrowse, BrowseError> {
    let query = filters.query.trim().to_owned();
    let search = (!query.is_empty()).then(|| folded(&query));
    let after = filters
        .cursor
        .as_deref()
        .map(|cursor| decode(cursor, search.as_deref()))
        .transpose()?;
    let limit = if after.is_some() {
        PAGE_SIZE
    } else {
        filters.loaded.map_or(PAGE_SIZE, |count| {
            count.clamp(PAGE_SIZE, MAX_LOADED_WATERMARK)
        })
    };
    let cursor = if filters.append {
        String::new()
    } else {
        filters.cursor.clone().unwrap_or_default()
    };
    let total_items: i64 = rows.iter().map(|row| row.total_items).sum();
    let totals = format!(
        "{} watchlist{}, {} item{}",
        format_count(rows.len()),
        if rows.len() == 1 { "" } else { "s" },
        format_count(total_items),
        if total_items == 1 { "" } else { "s" }
    );
    let prioritize_covers = after.is_none();

    if let Some(needle) = search {
        let mut ordered: Vec<_> = rows
            .iter()
            .filter(|row| folded(&row.record.name).contains(&needle))
            .collect();
        ordered.sort_by(|left, right| left.record.compare_recency(right.record));
        let total_matches = ordered.len();
        let (card_ids, next_keyset) = page_ids(&ordered, after.as_ref(), limit);
        let search_key = Some(needle);
        let next_cursor = next_keyset
            .as_ref()
            .map(|next| encode(next, &search_key))
            .transpose()?;
        let sections = (!card_ids.is_empty())
            .then_some(BrowseSection {
                title: None,
                key: "",
                collapsible: false,
                create_tile: true,
                card_count: total_matches,
                cards: Vec::new(),
            })
            .into_iter()
            .collect();
        let summary = format!(
            "{} of {} watchlist{}",
            format_count(total_matches),
            format_count(rows.len()),
            if rows.len() == 1 { "" } else { "s" }
        );
        return Ok(PlannedBrowse {
            card_ids,
            cursor,
            prioritize_covers,
            view: BrowseView {
                query,
                heading: "Search results",
                summary,
                totals,
                sections,
                next_cursor,
                empty_message: (total_matches == 0).then_some("No watchlists match your search."),
                mode: BrowseMode::Search,
            },
        });
    }

    let (mut rotation, mut completed, mut empty, mut paused) = (Vec::new(), 0, 0, 0);
    for row in rows {
        match row.lifecycle() {
            WatchlistLifecycle::Rotation => rotation.push(row),
            WatchlistLifecycle::Completed => completed += 1,
            WatchlistLifecycle::Empty => empty += 1,
            WatchlistLifecycle::Paused => paused += 1,
        }
    }
    rotation.sort_by(|left, right| left.record.compare_recency(right.record));
    let (card_ids, next_keyset) = page_ids(&rotation, after.as_ref(), limit);
    let next_cursor = next_keyset
        .as_ref()
        .map(|next| encode(next, &None))
        .transpose()?;
    let mut sections = vec![BrowseSection {
        title: Some("Watchlists"),
        key: "",
        collapsible: false,
        create_tile: true,
        card_count: rotation.len(),
        cards: Vec::new(),
    }];
    for (title, key, card_count) in [
        ("Completed", WatchlistLifecycle::COMPLETED, completed),
        ("Empty", WatchlistLifecycle::EMPTY, empty),
        ("Paused", WatchlistLifecycle::PAUSED, paused),
    ] {
        if card_count > 0 {
            sections.push(BrowseSection {
                title: Some(title),
                key,
                collapsible: true,
                create_tile: false,
                card_count,
                cards: Vec::new(),
            });
        }
    }
    Ok(PlannedBrowse {
        card_ids,
        cursor,
        prioritize_covers,
        view: BrowseView {
            query: String::new(),
            heading: "Watchlists",
            summary: String::new(),
            totals,
            sections,
            next_cursor,
            empty_message: rows.is_empty().then_some("No watchlists yet."),
            mode: BrowseMode::Home,
        },
    })
}

fn page_ids(
    ordered: &[&BrowseRow<'_>],
    after: Option<&BrowseKeyset>,
    limit: usize,
) -> (Vec<i64>, Option<BrowseKeyset>) {
    let mut remaining = ordered
        .iter()
        .copied()
        .filter(|row| after.is_none_or(|cursor| cursor.is_before(row.record)));
    let page: Vec<_> = remaining.by_ref().take(limit).collect();
    let next_keyset = remaining
        .next()
        .and_then(|_| page.last().map(|row| BrowseKeyset::from_record(row.record)));
    (
        page.into_iter().map(|row| row.record.id).collect(),
        next_keyset,
    )
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
