use std::collections::HashMap;

use super::super::discovery::folded;
use super::super::format::format_count;
use super::super::storage::ItemCounts;
use super::super::{WatchlistLifecycle, WatchlistRecord, WatchlistSummary};
use super::{
    BrowseCard, BrowseError, BrowseFilters, BrowseSection, BrowseView, PAGE_SIZE, browse_card,
    decode, encode, mark_priority_covers,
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

pub(super) struct HomeCensus {
    pub(super) rotation: usize,
    pub(super) completed: usize,
    pub(super) empty: usize,
    pub(super) paused: usize,
    pub(super) watchlists: usize,
    pub(super) items: i64,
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

struct RotationCursorOffset(usize);

struct SearchCursorOffset(usize);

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
        Some(search) => search_plan(rows, query, cursor, offset, search, totals_line(rows)),
        None => home_plan(rows, cursor, offset),
    }
}

fn search_plan(
    rows: &[BrowseRow<'_>],
    query: String,
    cursor: String,
    offset: usize,
    search: String,
    totals: String,
) -> Result<PlannedBrowse, BrowseError> {
    let mut ordered = rows
        .iter()
        .filter(|row| folded(&row.record.name).contains(&search))
        .collect::<Vec<_>>();
    ordered.sort_by(|left, right| left.record.compare_recency(right.record));
    let total_matches = ordered.len();
    let (card_ids, next_offset) = page_search(&ordered, SearchCursorOffset(offset));
    let search = Some(search);
    let next_cursor = next_offset.map(|next| encode(next, &search)).transpose()?;
    let sections = (!card_ids.is_empty())
        .then_some(PlannedSection::Loaded {
            title: None,
            create_tile: true,
            card_count: total_matches,
        })
        .into_iter()
        .collect();
    let summary = summary_line(&query, total_matches, rows.len());
    Ok(PlannedBrowse {
        card_ids,
        query,
        cursor,
        heading: "Search results",
        summary,
        totals,
        sections,
        next_cursor,
        empty_message: (total_matches == 0).then_some("No watchlists match your search."),
        is_search: true,
    })
}

pub(super) fn home_page(
    census: HomeCensus,
    card_ids: Vec<i64>,
    cursor: String,
    next_cursor: Option<String>,
) -> PlannedBrowse {
    PlannedBrowse {
        card_ids,
        query: String::new(),
        cursor,
        heading: "Watchlists",
        summary: String::new(),
        totals: totals_text(census.watchlists, census.items),
        sections: home_sections(&census),
        next_cursor,
        empty_message: (census.watchlists == 0).then_some("No watchlists yet."),
        is_search: false,
    }
}

fn home_sections(census: &HomeCensus) -> Vec<PlannedSection> {
    let mut sections = vec![PlannedSection::Loaded {
        title: Some("Watchlists"),
        create_tile: true,
        card_count: census.rotation,
    }];
    for (title, key, count) in [
        ("Completed", WatchlistLifecycle::COMPLETED, census.completed),
        ("Empty", WatchlistLifecycle::EMPTY, census.empty),
        ("Paused", WatchlistLifecycle::PAUSED, census.paused),
    ] {
        if count > 0 {
            sections.push(PlannedSection::Deferred {
                title,
                key,
                card_count: count,
            });
        }
    }
    sections
}

fn home_plan(
    rows: &[BrowseRow<'_>],
    cursor: String,
    offset: usize,
) -> Result<PlannedBrowse, BrowseError> {
    let mut rotation = Vec::new();
    let mut completed = 0;
    let mut empty = 0;
    let mut paused = 0;
    let mut items = 0_i64;
    for row in rows {
        items += row.total_items;
        match row.lifecycle() {
            WatchlistLifecycle::Rotation => rotation.push(row),
            WatchlistLifecycle::Completed => completed += 1,
            WatchlistLifecycle::Empty => empty += 1,
            WatchlistLifecycle::Paused => paused += 1,
        }
    }
    rotation.sort_by(|left, right| left.record.compare_recency(right.record));
    let (card_ids, next_offset) = page_rotation(&rotation, RotationCursorOffset(offset));
    let next_cursor = next_offset.map(|next| encode(next, &None)).transpose()?;
    Ok(home_page(
        HomeCensus {
            rotation: rotation.len(),
            completed,
            empty,
            paused,
            watchlists: rows.len(),
            items,
        },
        card_ids,
        cursor,
        next_cursor,
    ))
}

fn page_rotation(
    rotation: &[&BrowseRow<'_>],
    offset: RotationCursorOffset,
) -> (Vec<i64>, Option<usize>) {
    page_ids(rotation, offset.0)
}

fn page_search(
    matches: &[&BrowseRow<'_>],
    offset: SearchCursorOffset,
) -> (Vec<i64>, Option<usize>) {
    page_ids(matches, offset.0)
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

fn summary_line(query: &str, matches: usize, total: usize) -> String {
    if query.is_empty() {
        return String::new();
    }
    format!(
        "{} of {} watchlist{}",
        format_count(matches),
        format_count(total),
        if total == 1 { "" } else { "s" }
    )
}

fn totals_line(rows: &[BrowseRow<'_>]) -> String {
    totals_text(
        rows.len(),
        rows.iter().map(|row| row.total_items).sum::<i64>(),
    )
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
