mod home;
mod search;

use std::collections::HashMap;

use super::super::discovery::folded;
use super::super::format::format_count;
use super::super::storage::ItemCounts;
use super::super::{WatchlistLifecycle, WatchlistRecord, WatchlistSummary};
use super::{
    BrowseCard, BrowseError, BrowseFilters, BrowseSection, BrowseView, PAGE_SIZE, browse_card,
    decode, mark_priority_covers,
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
    is_search: bool,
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
        if let Some(primary) = sections.iter_mut().find(|section| !section.collapsible) {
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
            is_search: self.is_search,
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
    let offset = match filters.cursor.as_deref() {
        Some(cursor) => decode(cursor, search.as_deref())?,
        None => 0,
    };
    let cursor = filters.cursor.clone().unwrap_or_default();
    match search {
        Some(search) => search::plan(rows, query, cursor, offset, search),
        None => home::plan(rows, cursor, offset),
    }
}

fn page_ids(ordered: &[&BrowseRow<'_>], offset: usize) -> (Vec<i64>, Option<usize>) {
    let next = offset.saturating_add(PAGE_SIZE);
    let card_ids = ordered
        .iter()
        .skip(offset)
        .take(PAGE_SIZE)
        .map(|row| row.record.id)
        .collect();
    (card_ids, (next < ordered.len()).then_some(next))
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
