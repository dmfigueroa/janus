use janus_v2::browse::{BrowseCard, BrowseError, BrowseFilters, BrowseView};
use janus_v2::{ItemOrderMode, WatchlistItem, WatchlistRecord, WatchlistStats, WatchlistSummary};

fn item(episode: Option<&str>, season: Option<i64>, source: &str, media: &str) -> WatchlistItem {
    WatchlistItem {
        id: 1,
        watchlist_id: 1,
        tmdb_id: "entry-1".into(),
        source: source.into(),
        media_type: media.into(),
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
    total: usize,
    watched: usize,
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
            cover_media_type: Some("movie".into()),
        },
    }
}

fn filters() -> BrowseFilters {
    BrowseFilters::default()
}

fn search_filters(query: &str, cursor: Option<String>) -> BrowseFilters {
    BrowseFilters {
        query: query.into(),
        cursor,
    }
}

fn home_summaries() -> Vec<WatchlistSummary> {
    vec![
        summary(1, "Watched", "2020-01-03", Some("2020-01-05"), false, 2, 1),
        summary(2, "Paused", "2020-01-01", None, true, 2, 0),
        summary(3, "Empty", "2020-01-02", None, false, 0, 0),
        summary(4, "Done", "2020-01-04", None, false, 2, 2),
    ]
}

fn search_lists() -> Vec<WatchlistSummary> {
    (1..=51)
        .map(|id| summary(id, &format!("List {id}"), "2020-01-01", None, false, 1, 0))
        .collect()
}

fn card_for(id: i64, summaries: &[WatchlistSummary]) -> BrowseCard {
    BrowseView::build(summaries, &filters())
        .expect("browse view")
        .sections
        .into_iter()
        .flat_map(|section| section.cards)
        .find(|card| card.id == id)
        .expect("card")
}

#[test]
fn home_groups_watchlists_into_lifecycle_sections() {
    let view = BrowseView::build(&home_summaries(), &filters()).unwrap();
    let titles = view
        .sections
        .iter()
        .map(|section| (section.title, section.cards.len()))
        .collect::<Vec<_>>();
    assert_eq!(
        titles,
        vec![
            (Some("Watchlists"), 1),
            (Some("Completed"), 1),
            (Some("Empty"), 1),
            (Some("Paused"), 1),
        ]
    );
}

#[test]
fn home_orders_active_cards_by_v1_recency() {
    let older_before_newer = vec![
        summary(1, "Later", "2020-01-03", Some("2020-01-05"), false, 2, 1),
        summary(8, "Earlier", "2020-01-04", Some("2020-01-02"), false, 2, 1),
    ];
    let cases: [(&str, Vec<WatchlistSummary>, Vec<i64>); 2] = [
        ("lifecycle home", home_summaries(), vec![1]),
        ("older watch before newer", older_before_newer, vec![8, 1]),
    ];
    for (label, summaries, expected) in cases {
        let view = BrowseView::build(&summaries, &filters()).expect("home view");
        let active = view
            .sections
            .into_iter()
            .find(|section| section.title == Some("Watchlists"))
            .expect("active section");
        let ids = active.cards.iter().map(|card| card.id).collect::<Vec<_>>();
        assert_eq!(ids, expected, "{label}");
    }
}

#[test]
fn completed_section_is_collapsible() {
    let view = BrowseView::build(&home_summaries(), &filters()).unwrap();
    let completed = view
        .sections
        .iter()
        .find(|section| section.title == Some("Completed"))
        .expect("completed section");
    assert!(completed.collapsible);
}

#[test]
fn search_matches_unicode_names_after_nfc_and_case_folding() {
    let summaries = vec![
        summary(41, "Café 東京", "2020-01-01", None, false, 1, 0),
        summary(42, "ΟΣ", "2020-01-02", None, false, 1, 0),
    ];
    for (label, query, id) in [
        ("combining acute", "CAFE\u{301}", 41),
        ("greek case fold", "ος", 42),
    ] {
        let view = BrowseView::build(&summaries, &search_filters(query, None)).unwrap();
        assert_eq!(view.sections[0].cards.len(), 1, "{label}");
        assert_eq!(view.sections[0].cards[0].id, id, "{label}");
        assert_eq!(view.summary, "1 of 2 watchlists", "{label}");
    }
}

#[test]
fn search_first_page_holds_fifty_matching_cards() {
    let first = BrowseView::build(&search_lists(), &search_filters("list", None)).unwrap();
    assert_eq!(first.sections[0].cards.len(), 50);
}

#[test]
fn search_cursor_continues_with_the_remaining_page() {
    let summaries = search_lists();
    let first = BrowseView::build(&summaries, &search_filters("list", None)).unwrap();
    let cursor = first.next_cursor.expect("first page cursor");
    let second = BrowseView::build(&summaries, &search_filters("list", Some(cursor))).unwrap();
    assert_eq!(second.sections[0].cards.len(), 1);
    assert_eq!(second.sections[0].cards[0].id, 51);
    assert!(second.next_cursor.is_none());
}

#[test]
fn search_cursor_is_bound_to_its_query() {
    let summaries = search_lists();
    let first = BrowseView::build(&summaries, &search_filters("list", None)).unwrap();
    let cursor = first.next_cursor.expect("first page cursor");
    let error = BrowseView::build(&summaries, &search_filters("other", Some(cursor)))
        .expect_err("cursor from another query");
    assert!(matches!(error, BrowseError::InvalidCursor), "{error:?}");
}

#[test]
fn card_next_label_uses_season_episode_marker() {
    let mut summaries = vec![summary(1, "List", "2020-01-01", None, true, 2, 1)];
    summaries[0].stats.next_unwatched = Some(item(Some("3"), Some(2), "tmdb", "episode"));
    assert_eq!(
        card_for(1, &summaries).next_label.as_deref(),
        Some("S2:E3 • Episode title")
    );
}

#[test]
fn card_paused_since_formats_the_paused_date() {
    let summaries = vec![summary(1, "List", "2020-01-01", None, true, 2, 1)];
    assert_eq!(
        card_for(1, &summaries).paused_since.as_deref(),
        Some("January 5, 2021")
    );
}

#[test]
fn card_cover_uses_the_tmdb_poster_url() {
    let summaries = vec![summary(1, "List", "2020-01-01", None, true, 2, 1)];
    assert_eq!(
        card_for(1, &summaries).cover,
        "https://image.tmdb.org/t/p/w500/poster.jpg"
    );
}

#[test]
fn card_movie_cover_is_not_an_episode() {
    let summaries = vec![summary(1, "List", "2020-01-01", None, true, 2, 1)];
    assert!(!card_for(1, &summaries).cover_is_episode);
}

#[test]
fn card_shows_progress_when_any_item_is_watched() {
    let summaries = vec![summary(1, "List", "2020-01-01", None, true, 2, 1)];
    assert!(card_for(1, &summaries).show_progress);
}

#[test]
fn next_item_markers_cover_custom_and_seasonless_episodes() {
    for (label, next, expected) in [
        (
            "custom episode",
            item(Some("7"), Some(1), "custom", "episode"),
            "7 • Episode title",
        ),
        (
            "seasonless anime",
            item(Some("7"), None, "tmdb", "anime"),
            "E7 • Episode title",
        ),
        (
            "seasonless movie",
            item(Some("7"), None, "tmdb", "movie"),
            "7 • Episode title",
        ),
    ] {
        let mut summaries = vec![summary(1, "List", "2020-01-01", None, false, 1, 0)];
        summaries[0].stats.next_unwatched = Some(next);
        assert_eq!(
            card_for(1, &summaries).next_label.as_deref(),
            Some(expected),
            "{label}"
        );
    }
}
