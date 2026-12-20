mod home;
mod search;

use std::collections::HashMap;

use super::super::discovery::folded;
use super::super::format::format_count;
use super::super::storage::ItemCounts;
use super::super::{WatchlistLifecycle, WatchlistRecord, WatchlistSummary};
use super::{
    BrowseCard, BrowseError, BrowseFilters, BrowseKeyset, BrowseSection, BrowseView,
    MAX_LOADED_WATERMARK, PAGE_SIZE, browse_card, decode, mark_priority_covers,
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
    query: String,
    cursor: String,
    heading: &'static str,
    summary: String,
    totals: String,
    sections: Vec<PlannedSection>,
    next_cursor: Option<String>,
    empty_message: Option<&'static str>,
    mode: super::BrowseMode,
    prioritize_covers: bool,
}

enum PlannedSection {
    Loaded {
        title: Option<&'static str>,
        create_tile: bool,
        card_count: usize,
    },
    Deferred {
        title: &'static str,
        key: &'static str,
        card_count: usize,
    },
}

impl PlannedBrowse {
    pub(super) fn finish(self, summaries: &[WatchlistSummary]) -> BrowseView {
        let cards = self.cards_for(summaries);
        self.into_view(cards)
    }

    fn cards_for(&self, summaries: &[WatchlistSummary]) -> Vec<BrowseCard> {
        let by_id = summaries
            .iter()
            .map(|summary| (summary.watchlist.id, summary))
            .collect::<HashMap<_, _>>();
        self.card_ids
            .iter()
            .filter_map(|id| by_id.get(id).copied())
            .map(|summary| browse_card(summary, &self.query, &self.cursor))
            .collect()
    }

    fn into_view(self, mut cards: Vec<BrowseCard>) -> BrowseView {
        let mut sections = self
            .sections
            .into_iter()
            .map(|section| match section {
                PlannedSection::Loaded {
                    title,
                    create_tile,
                    card_count,
                } => BrowseSection {
                    title,
                    key: "",
                    collapsible: false,
                    create_tile,
                    card_count,
                    cards: std::mem::take(&mut cards),
                },
                PlannedSection::Deferred {
                    title,
                    key,
                    card_count,
                } => BrowseSection {
                    title: Some(title),
                    key,
                    collapsible: true,
                    create_tile: false,
                    card_count,
                    cards: Vec::new(),
                },
            })
            .collect::<Vec<_>>();
        if self.prioritize_covers
            && let Some(primary) = sections.iter_mut().find(|section| !section.collapsible)
        {
            mark_priority_covers(&mut primary.cards);
        }
        BrowseView {
            query: self.query,
            heading: self.heading,
            summary: self.summary,
            totals: self.totals,
            sections,
            next_cursor: self.next_cursor,
            empty_message: self.empty_message,
            mode: self.mode,
        }
    }
}

pub(super) fn from_summaries(
    summaries: &[WatchlistSummary],
    filters: &BrowseFilters,
) -> Result<BrowseView, BrowseError> {
    let rows = summaries
        .iter()
        .map(|summary| BrowseRow {
            record: &summary.watchlist,
            total_items: summary.stats.total_items,
            watched_items: summary.stats.watched_items,
        })
        .collect::<Vec<_>>();
    Ok(plan(&rows, filters)?.finish(summaries))
}

pub(super) fn from_records(
    headers: &[WatchlistRecord],
    counts: &HashMap<i64, ItemCounts>,
    filters: &BrowseFilters,
) -> Result<PlannedBrowse, BrowseError> {
    let rows = headers
        .iter()
        .map(|record| {
            let item_counts = counts.get(&record.id).copied().unwrap_or_default();
            BrowseRow {
                record,
                total_items: item_counts.total_items,
                watched_items: item_counts.watched_items,
            }
        })
        .collect::<Vec<_>>();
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
    match search {
        Some(search) => search::plan(rows, query, cursor, after.as_ref(), limit, search),
        None => home::plan(rows, cursor, after.as_ref(), limit),
    }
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
    let page = remaining.by_ref().take(limit).collect::<Vec<_>>();
    let next_keyset = remaining
        .next()
        .and_then(|_| page.last().map(|row| BrowseKeyset::from_record(row.record)));
    let card_ids = page.into_iter().map(|row| row.record.id).collect();
    (card_ids, next_keyset)
}

fn totals_text(watchlists: usize, items: i64) -> String {
    format!(
        "{} watchlist{}, {} item{}",
        format_count(watchlists),
        if watchlists == 1 { "" } else { "s" },
        format_count(items),
        if items == 1 { "" } else { "s" }
    )
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
