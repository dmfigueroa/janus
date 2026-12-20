use std::collections::HashMap;

use super::super::discovery::folded;
use super::super::format::format_count;
use super::super::storage::ItemCounts;
use super::super::{WatchlistLifecycle, WatchlistRecord, WatchlistSummary};
use super::{
    BrowseError, BrowseFilters, BrowseKeyset, BrowseMode, BrowseSection, BrowseView, MAX_LOADED_WATERMARK, PAGE_SIZE,
    browse_card, decode, encode, mark_priority_covers,
};

struct BrowseRow<'a> {
    record: &'a WatchlistRecord,
    total_items: i64,
    watched_items: i64,
}
impl BrowseRow<'_> {
    fn lifecycle(&self) -> WatchlistLifecycle {
        WatchlistLifecycle::classify(self.total_items, self.watched_items, self.record.is_paused())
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
        let by_id: HashMap<i64, &WatchlistSummary> =
            summaries.iter().map(|summary| (summary.watchlist.id, summary)).collect();
        let mut cards: Vec<_> = self
            .card_ids
            .iter()
            .filter_map(|id| by_id.get(id).copied())
            .map(|summary| browse_card(summary, &self.view.query, &self.cursor))
            .collect();
        if self.prioritize_covers {
            mark_priority_covers(&mut cards);
        }
        if let Some(primary) = self.view.sections.iter_mut().find(|section| !section.collapsible) {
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
            BrowseRow { record, total_items: item_counts.total_items, watched_items: item_counts.watched_items }
        })
        .collect();
    plan(&rows, filters)
}

fn plan(rows: &[BrowseRow<'_>], filters: &BrowseFilters) -> Result<PlannedBrowse, BrowseError> {
    let query = filters.query.trim().to_owned();
    let search = (!query.is_empty()).then(|| folded(&query));
    let after = filters.cursor.as_deref().map(|cursor| decode(cursor, search.as_deref())).transpose()?;
    let limit = if after.is_some() {
        PAGE_SIZE
    } else {
        filters.loaded.map_or(PAGE_SIZE, |count| count.clamp(PAGE_SIZE, MAX_LOADED_WATERMARK))
    };
    let cursor = if filters.append { String::new() } else { filters.cursor.clone().unwrap_or_default() };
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
        let mut ordered: Vec<_> = rows.iter().filter(|row| folded(&row.record.name).contains(&needle)).collect();
        ordered.sort_by(|left, right| left.record.compare_recency(right.record));
        let total_matches = ordered.len();
        let (card_ids, next_keyset) = page_ids(&ordered, after.as_ref(), limit);
        let search_key = Some(needle);
        let next_cursor = next_keyset.as_ref().map(|next| encode(next, &search_key)).transpose()?;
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
    let next_cursor = next_keyset.as_ref().map(|next| encode(next, &None)).transpose()?;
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
    let mut remaining = ordered.iter().copied().filter(|row| after.is_none_or(|cursor| cursor.is_before(row.record)));
    let page: Vec<_> = remaining.by_ref().take(limit).collect();
    let next_keyset = remaining.next().and_then(|_| page.last().map(|row| BrowseKeyset::from_record(row.record)));
    (page.into_iter().map(|row| row.record.id).collect(), next_keyset)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::watchlists::test_record;
    use proptest::prelude::*;

    #[derive(Clone, Debug)]
    struct ListSpec {
        last_watched_at: Option<String>,
        created_at: String,
        total_items: i64,
        watched_items: i64,
        paused: bool,
        tag: &'static str,
    }

    fn stamp_strategy() -> impl Strategy<Value = String> {
        (1_u32..=28, 0_u32..=23, 0_u32..=59)
            .prop_map(|(day, hour, min)| format!("2025-01-{day:02} {hour:02}:{min:02}:00.000"))
    }
    fn list_spec_strategy() -> impl Strategy<Value = ListSpec> {
        (
            prop::option::of(stamp_strategy()),
            stamp_strategy(),
            0_i64..=5,
            0_i64..=5,
            any::<bool>(),
            prop::sample::select(vec!["Alpha", "Beta", "Café", "Delta"]),
        )
            .prop_map(|(last_watched_at, created_at, total, watched_raw, paused, tag)| ListSpec {
                last_watched_at,
                created_at,
                total_items: total,
                watched_items: watched_raw.min(total),
                paused,
                tag,
            })
    }
    fn records_and_counts(specs: &[ListSpec]) -> (Vec<WatchlistRecord>, HashMap<i64, ItemCounts>) {
        let mut records = Vec::with_capacity(specs.len());
        let mut counts = HashMap::with_capacity(specs.len());
        for (index, spec) in specs.iter().enumerate() {
            let id = i64::try_from(index + 1).unwrap();
            let mut record = test_record(id, format!("{} #{id}", spec.tag));
            record.created_at = spec.created_at.clone();
            record.last_watched_at = spec.last_watched_at.clone();
            record.paused_at = spec.paused.then(|| "2025-01-01 00:00:00".to_owned());
            records.push(record);
            counts.insert(id, ItemCounts { total_items: spec.total_items, watched_items: spec.watched_items });
        }
        (records, counts)
    }

    #[test]
    fn cursor_rejects_mismatched_search_and_corrupted_payloads() {
        let mut record = test_record(7, "Sci-Fi");
        record.created_at = "2025-01-01 00:00:00".into();
        record.last_watched_at = Some("2025-01-02 00:00:00.000".into());
        let key = BrowseKeyset::from_record(&record);
        let home_cursor = encode(&key, &None).unwrap();
        let search_cursor = encode(&key, &Some("sci".into())).unwrap();
        assert!(decode(&home_cursor, None).is_ok() && decode(&home_cursor, Some("sci")).is_err());
        assert!(
            decode(&search_cursor, None).is_err()
                && decode(&search_cursor, Some("other")).is_err()
                && decode("not-valid-base64!!!", None).is_err()
        );
    }

    proptest! {
        #[test]
        fn keyset_pagination_walks_every_ordered_row_exactly_once(specs in prop::collection::vec(list_spec_strategy(), 0..65), page_limit in 1_usize..=15) {
            let (records, counts) = records_and_counts(&specs);
            let rows: Vec<BrowseRow<'_>> = records.iter().map(|record| {
                let count = counts[&record.id];
                BrowseRow { record, total_items: count.total_items, watched_items: count.watched_items }
            }).collect();
            let mut ordered: Vec<&BrowseRow<'_>> = rows.iter().collect();
            ordered.sort_by(|left, right| left.record.compare_recency(right.record));
            let (mut walked, mut after, mut pages) = (Vec::new(), None, 0_usize);
            loop {
                let (ids, next) = page_ids(&ordered, after.as_ref(), page_limit);
                prop_assert!(ids.len() <= page_limit);
                walked.extend(ids);
                pages += 1;
                match next { Some(keyset) => after = Some(keyset), None => break }
                prop_assert!(pages <= ordered.len() + 1, "pagination failed to terminate");
            }
            prop_assert_eq!(walked, ordered.iter().map(|row| row.record.id).collect::<Vec<_>>());
        }

        #[test]
        fn home_and_search_plans_partition_lifecycles_and_paginate_completely(
            specs in prop::collection::vec(list_spec_strategy(), 0..65),
            query in prop::sample::select(vec!["", "alpha", "CAFE\u{0301}", "missing"]),
        ) {
            let (records, counts) = records_and_counts(&specs);
            let (mut walked, mut cursor) = (Vec::new(), None);
            loop {
                let planned = from_records(&records, &counts, &BrowseFilters { query: query.to_owned(), cursor: cursor.clone(), loaded: None, append: cursor.is_some() }).unwrap();
                walked.extend(planned.card_ids.iter().copied());
                match planned.view.next_cursor { Some(next) => cursor = Some(next), None => break }
            }
            let mut expected: Vec<&WatchlistRecord> = if query.is_empty() {
                records.iter().filter(|record| {
                    let count = counts[&record.id];
                    WatchlistLifecycle::classify(count.total_items, count.watched_items, record.is_paused()) == WatchlistLifecycle::Rotation
                }).collect()
            } else {
                let needle = folded(query);
                records.iter().filter(|record| folded(&record.name).contains(&needle)).collect()
            };
            expected.sort_by(|left, right| left.compare_recency(right));
            prop_assert_eq!(walked, expected.into_iter().map(|record| record.id).collect::<Vec<_>>());
        }
    }
}
