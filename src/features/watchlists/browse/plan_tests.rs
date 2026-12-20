use super::*;
use crate::features::watchlists::ItemOrderMode;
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
        .prop_map(
            |(last_watched_at, created_at, total, watched_raw, paused, tag)| ListSpec {
                last_watched_at,
                created_at,
                total_items: total,
                watched_items: watched_raw.min(total),
                paused,
                tag,
            },
        )
}

fn records_and_counts(specs: &[ListSpec]) -> (Vec<WatchlistRecord>, HashMap<i64, ItemCounts>) {
    let mut records = Vec::with_capacity(specs.len());
    let mut counts = HashMap::with_capacity(specs.len());
    for (index, spec) in specs.iter().enumerate() {
        let id = i64::try_from(index + 1).unwrap();
        records.push(WatchlistRecord {
            id,
            name: format!("{} #{id}", spec.tag),
            description: None,
            created_at: spec.created_at.clone(),
            updated_at: None,
            last_watched_at: spec.last_watched_at.clone(),
            rotation_entry_position: None,
            last_item_added_at: None,
            item_order_mode: ItemOrderMode::Release,
            paused_at: spec.paused.then(|| "2025-01-01 00:00:00".to_owned()),
        });
        counts.insert(
            id,
            ItemCounts {
                total_items: spec.total_items,
                watched_items: spec.watched_items,
            },
        );
    }
    (records, counts)
}

#[test]
fn cursor_rejects_mismatched_search_and_corrupted_payloads() {
    let record = WatchlistRecord {
        id: 7,
        name: "Sci-Fi".into(),
        description: None,
        created_at: "2025-01-01 00:00:00".into(),
        updated_at: None,
        last_watched_at: Some("2025-01-02 00:00:00.000".into()),
        rotation_entry_position: None,
        last_item_added_at: None,
        item_order_mode: ItemOrderMode::Release,
        paused_at: None,
    };
    let key = BrowseKeyset::from_record(&record);
    let home_cursor = super::super::encode(&key, &None).unwrap();
    let search_cursor = super::super::encode(&key, &Some("sci".into())).unwrap();

    assert!(decode(&home_cursor, None).is_ok());
    assert!(decode(&home_cursor, Some("sci")).is_err());
    assert!(decode(&search_cursor, None).is_err());
    assert!(decode(&search_cursor, Some("other")).is_err());
    assert!(decode("not-valid-base64!!!", None).is_err());
}

proptest! {
    #[test]
    fn keyset_pagination_walks_every_ordered_row_exactly_once(
        specs in prop::collection::vec(list_spec_strategy(), 0..65),
        page_limit in 1_usize..=15,
    ) {
        let (records, counts) = records_and_counts(&specs);
        let rows: Vec<BrowseRow<'_>> = records
            .iter()
            .map(|record| {
                let c = counts[&record.id];
                BrowseRow {
                    record,
                    total_items: c.total_items,
                    watched_items: c.watched_items,
                }
            })
            .collect();
        let mut ordered: Vec<&BrowseRow<'_>> = rows.iter().collect();
        ordered.sort_by(|left, right| left.record.compare_recency(right.record));

        let mut walked = Vec::new();
        let mut after: Option<BrowseKeyset> = None;
        let mut pages = 0_usize;
        loop {
            let (ids, next) = page_ids(&ordered, after.as_ref(), page_limit);
            prop_assert!(ids.len() <= page_limit);
            walked.extend(ids);
            pages += 1;
            match next {
                Some(keyset) => after = Some(keyset),
                None => break,
            }
            prop_assert!(pages <= ordered.len() + 1, "pagination failed to terminate");
        }
        let expected: Vec<i64> = ordered.iter().map(|row| row.record.id).collect();
        prop_assert_eq!(walked, expected);
    }

    #[test]
    fn home_and_search_plans_partition_lifecycles_and_paginate_completely(
        specs in prop::collection::vec(list_spec_strategy(), 0..65),
        query in prop::sample::select(vec!["", "alpha", "CAFE\u{0301}", "missing"]),
    ) {
        let (records, counts) = records_and_counts(&specs);
        let mut walked = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let planned = from_records(
                &records,
                &counts,
                &BrowseFilters {
                    query: query.to_owned(),
                    cursor: cursor.clone(),
                    loaded: None,
                    append: cursor.is_some(),
                },
            )
            .unwrap();
            walked.extend(planned.card_ids.iter().copied());
            match planned.view.next_cursor {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        let mut expected: Vec<&WatchlistRecord> = if query.is_empty() {
            records
                .iter()
                .filter(|record| {
                    let c = counts[&record.id];
                    WatchlistLifecycle::classify(c.total_items, c.watched_items, record.is_paused())
                        == WatchlistLifecycle::Rotation
                })
                .collect()
        } else {
            let needle = folded(query);
            records
                .iter()
                .filter(|record| folded(&record.name).contains(&needle))
                .collect()
        };
        expected.sort_by(|left, right| left.compare_recency(right));
        let expected_ids: Vec<i64> = expected.into_iter().map(|record| record.id).collect();
        prop_assert_eq!(walked, expected_ids);
    }
}
