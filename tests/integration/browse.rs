use janus_v2::{
    ItemOrderMode, MediaType, WatchlistItem, WatchlistRecord, WatchlistStats, WatchlistSummary,
    browse::{BrowseFilters, BrowseView},
};

fn item(episode: Option<&str>, season: Option<i64>, source: &str, media: MediaType) -> WatchlistItem {
    WatchlistItem {
        id: 1,
        watchlist_id: 1,
        tmdb_id: "entry-1".into(),
        source: source.into(),
        media_type: media,
        title: "Episode title".into(),
        parent_id: None,
        parent_title: None,
        season,
        episode: episode.map(str::to_owned),
        poster_path: None,
        release_date: None,
        vote_average: None,
        runtime: None,
        custom_rank: None,
        is_watched: false,
        authors: None,
        added_at: "2020-01-01 00:00:00".into(),
    }
}

fn summary(
    id: i64,
    name: &str,
    created: &str,
    last_watched: Option<&str>,
    paused: bool,
    total: i64,
    watched: i64,
) -> WatchlistSummary {
    WatchlistSummary {
        watchlist: WatchlistRecord {
            id,
            name: name.into(),
            description: None,
            item_order_mode: ItemOrderMode::Release,
            created_at: created.into(),
            updated_at: None,
            last_watched_at: last_watched.map(str::to_owned),
            rotation_entry_position: None,
            last_item_added_at: None,
            paused_at: paused.then(|| "2021-01-05T00:00:00.000Z".into()),
        },
        stats: WatchlistStats {
            total_items: total,
            watched_items: watched,
            progress: if total == 0 {
                0
            } else if total == watched {
                100
            } else {
                50
            },
            next_unwatched: None,
            cover_image: Some("/poster.jpg".into()),
            cover_media_type: Some(MediaType::Movie),
        },
    }
}

fn card_for(id: i64, summaries: &[WatchlistSummary]) -> janus_v2::browse::BrowseCard {
    let rendered = BrowseView::build(summaries, &BrowseFilters::default())
        .unwrap()
        .sections
        .into_iter()
        .flat_map(|section| section.cards)
        .find(|card| card.id == id);
    if let Some(card) = rendered {
        return card;
    }
    for key in ["completed", "empty", "paused"] {
        let Some(cards) = BrowseView::section_cards(summaries, key) else {
            continue;
        };
        if let Some(card) = cards.into_iter().find(|card| card.id == id) {
            return card;
        }
    }
    panic!("missing card {id}");
}

#[test]
fn home_groups_and_orders_lifecycle_sections() {
    let summaries = vec![
        summary(1, "Empty paused", "2020-01-01", None, true, 0, 0),
        summary(2, "Done paused", "2020-01-02", None, true, 2, 2),
        summary(3, "Paused", "2020-01-03", None, true, 2, 1),
        summary(4, "Active", "2020-01-04", Some("2020-01-05"), false, 2, 1),
    ];
    let view = BrowseView::build(&summaries, &BrowseFilters::default()).unwrap();
    assert!(!view.is_search());
    assert_eq!(serde_json::to_value(&view).unwrap()["is_search"], false);
    let placed = view
        .sections
        .iter()
        .map(|section| (section.title, section.count_label(), section.cards.len()))
        .collect::<Vec<_>>();
    assert_eq!(
        placed,
        vec![
            (Some("Watchlists"), "1".to_owned(), 1),
            (Some("Completed"), "1".to_owned(), 0),
            (Some("Empty"), "1".to_owned(), 0),
            (Some("Paused"), "1".to_owned(), 0),
        ]
    );
    assert_eq!(view.sections[0].cards[0].id, 4);
    assert_eq!(BrowseView::section_cards(&summaries, "completed").unwrap()[0].id, 2);
    assert_eq!(BrowseView::section_cards(&summaries, "empty").unwrap()[0].id, 1);
    assert_eq!(BrowseView::section_cards(&summaries, "paused").unwrap()[0].id, 3);
    assert!(BrowseView::section_cards(&summaries, "unknown").is_none());
}

#[test]
fn search_matches_unicode_names_after_nfc_and_case_folding() {
    let summaries = vec![
        summary(41, "Café 東京", "2020-01-01", None, false, 1, 0),
        summary(42, "ΟΣ", "2020-01-02", None, false, 1, 0),
    ];
    for (query, expected_id, expected_summary) in [("CAFE\u{301}", 41, Some("1 of 2 watchlists")), ("ος", 42, None)] {
        let view = BrowseView::build(&summaries, &BrowseFilters { query: query.into(), ..Default::default() }).unwrap();
        assert!(view.is_search(), "{query}");
        assert_eq!(serde_json::to_value(&view).unwrap()["is_search"], true, "{query}");
        assert_eq!(view.sections[0].cards.len(), 1, "{query}");
        assert_eq!(view.sections[0].cards[0].id, expected_id, "{query}");
        if let Some(summary_line) = expected_summary {
            assert_eq!(view.summary, summary_line, "{query}");
        }
    }
}

#[test]
fn search_pagination_and_cursor_binding() {
    let summaries =
        (1..=51).map(|id| summary(id, &format!("List {id}"), "2020-01-01", None, false, 1, 0)).collect::<Vec<_>>();
    let first = BrowseView::build(&summaries, &BrowseFilters { query: "list".into(), ..Default::default() }).unwrap();
    assert_eq!(first.sections[0].cards.len(), 50);
    let cursor = first.next_cursor.expect("first page continues");

    let second = BrowseView::build(
        &summaries,
        &BrowseFilters { query: "list".into(), cursor: Some(cursor.clone()), ..Default::default() },
    )
    .unwrap();
    assert_eq!(second.sections[0].cards.len(), 1);
    assert!(second.next_cursor.is_none());

    assert!(
        BrowseView::build(
            &summaries,
            &BrowseFilters { query: "other".into(), cursor: Some(cursor), ..Default::default() },
        )
        .is_err()
    );
}

#[test]
fn home_pages_rotation_and_counts_other_lifecycles_without_cards() {
    let mut summaries =
        (1..=51).map(|id| summary(id, &format!("Active {id}"), "2020-01-01", None, false, 2, 1)).collect::<Vec<_>>();
    summaries.push(summary(100, "Done", "2020-01-02", None, false, 2, 2));
    summaries.push(summary(101, "Shelf", "2020-01-03", None, false, 0, 0));
    summaries.push(summary(102, "Later", "2020-01-04", None, true, 2, 0));
    let first = BrowseView::build(&summaries, &BrowseFilters::default()).unwrap();
    assert_eq!(first.sections[0].cards.len(), 50);
    assert_eq!(first.sections[0].count_label(), "51");
    assert_eq!(first.sections[0].cards[0].id, 1);
    assert_eq!(first.sections[0].cards[49].id, 50);
    assert!(first.sections[1..].iter().all(|section| section.cards.is_empty() && section.count_label() == "1"));
    assert_eq!(first.totals, "54 watchlists, 106 items");
    let cursor = first.next_cursor.expect("rotation continues");
    let second = BrowseView::build(&summaries, &BrowseFilters { cursor: Some(cursor), ..Default::default() }).unwrap();
    assert_eq!(second.sections[0].cards.len(), 1);
    assert_eq!(second.sections[0].cards[0].id, 51);
    assert!(second.next_cursor.is_none());
    assert_eq!(second.sections[0].count_label(), "51");
    assert_eq!(second.sections.iter().filter(|section| section.collapsible).count(), 3);
}

#[test]
fn card_formatting_and_labels() {
    let mut summaries = vec![summary(1, "List", "2020-01-01", None, true, 1_284, 1_024)];
    summaries[0].stats.next_unwatched = Some(item(Some("3"), Some(2), "tmdb", MediaType::Episode));
    let mut offset_list = summary(2, "Offset", "2020-01-01", None, true, 2, 1);
    offset_list.watchlist.paused_at = Some("2025-12-31T23:30:00-08:00".into());
    let mut epoch_list = summary(3, "Epoch", "2020-01-01", None, true, 2, 1);
    epoch_list.watchlist.paused_at = Some("1970-01-01T00:00:00.000Z".into());
    summaries.extend([offset_list, epoch_list]);

    let view = BrowseView::build(&summaries, &BrowseFilters::default()).unwrap();
    assert_eq!(view.totals, "3 watchlists, 1,288 items");
    let card = card_for(1, &summaries);
    assert_eq!(card.watched_label(), "1,024");
    assert_eq!(card.total_label(), "1,284");
    assert_eq!(card.next_label.as_deref(), Some("S2:E3 • Episode title"));
    assert_eq!(card.paused_since.as_deref(), Some("January 5, 2021"));
    assert_eq!(card_for(2, &summaries).paused_since.as_deref(), Some("January 1, 2026"));
    assert_eq!(card_for(3, &summaries).paused_since, None);

    for (episode, season, source, media, expected) in [
        (Some("7"), Some(1), "custom", MediaType::Episode, "7 • Episode title"),
        (Some("7"), None, "tmdb", MediaType::Anime, "E7 • Episode title"),
        (Some("7"), None, "tmdb", MediaType::Movie, "7 • Episode title"),
    ] {
        let mut list = vec![summary(1, "List", "2020-01-01", None, false, 1, 0)];
        list[0].stats.next_unwatched = Some(item(episode, season, source, media));
        assert_eq!(card_for(1, &list).next_label.as_deref(), Some(expected), "{source}/{}", media.as_str());
    }
}

#[test]
fn card_cover_and_priority_marking() {
    let summaries = vec![
        summary(1, "First", "2020-01-04", None, false, 2, 1),
        summary(2, "Second", "2020-01-03", None, false, 2, 1),
        summary(3, "Third", "2020-01-02", None, false, 2, 1),
        summary(4, "Done", "2020-01-05", None, false, 2, 2),
    ];
    let view = BrowseView::build(&summaries, &BrowseFilters::default()).unwrap();
    let card = &view.sections[0].cards[0];
    assert_eq!(card.cover, "https://image.tmdb.org/t/p/w500/poster.jpg");
    assert!(!card.cover_is_episode);
    let flags = view.sections[0].cards.iter().map(|card| card.priority_cover).collect::<Vec<_>>();
    assert_eq!(flags, vec![true, true, false]);
    let completed = BrowseView::section_cards(&summaries, "completed").unwrap();
    assert!(!completed[0].priority_cover);
}

#[test]
fn keyset_cursor_stays_drift_free_rejects_offset_and_honors_loaded_watermark() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let mut summaries = (1..=65)
        .map(|id| {
            summary(
                id,
                &format!("Active {id:02}"),
                &format!("2020-01-{:02}", (id % 28) + 1),
                Some(&format!("2024-01-01 00:{:02}:00.000", id)),
                false,
                2,
                1,
            )
        })
        .collect::<Vec<_>>();
    let first = BrowseView::build(&summaries, &BrowseFilters::default()).unwrap();
    let cursor = first.next_cursor.expect("first page continues");

    // Rotate card #1 and anchor #50 to the back and pause #2.
    summaries[0].watchlist.last_watched_at = Some("2026-01-01 00:00:01.000".into());
    summaries[49].watchlist.last_watched_at = Some("2026-01-01 00:00:02.000".into());
    summaries[1].watchlist.paused_at = Some("2026-01-01T00:00:00.000Z".into());

    let second =
        BrowseView::build(&summaries, &BrowseFilters { cursor: Some(cursor), append: true, ..Default::default() })
            .unwrap();
    let ids = second.primary_cards().iter().map(|card| card.id).collect::<Vec<_>>();
    assert_eq!(ids, (51..=65).chain([1, 50]).collect::<Vec<_>>());
    assert!(second.primary_cards().iter().all(|c| c.cursor.is_empty() && !c.priority_cover));

    let legacy = URL_SAFE_NO_PAD.encode(r#"{"offset":50}"#);
    assert!(BrowseView::build(&summaries, &BrowseFilters { cursor: Some(legacy), ..Default::default() }).is_err());

    let watermarked = BrowseView::build(&summaries, &BrowseFilters { loaded: Some(60), ..Default::default() }).unwrap();
    assert_eq!(watermarked.loaded_count(), 60);
    assert!(watermarked.next_cursor.is_some());
}
