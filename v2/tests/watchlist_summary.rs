use janus_v2::{SummarySelection, WatchlistItem, build_stats, progress, stats_from_items};

fn item(id: i64, watched: bool, poster: Option<&str>, media: &str) -> WatchlistItem {
    WatchlistItem {
        id,
        watchlist_id: 1,
        tmdb_id: format!("tmdb-{id}"),
        source: "tmdb".into(),
        media_type: media.into(),
        title: format!("Item {id}"),
        parent_id: None,
        parent_title: None,
        season: None,
        episode: None,
        poster_path: poster.map(str::to_owned),
        release_date: None,
        vote_average: None,
        runtime: None,
        custom_rank: None,
        is_watched: watched,
        authors: None,
        added_at: "2020-01-01 00:00:00".into(),
    }
}

#[test]
fn empty_list_reports_zero_progress() {
    assert_eq!(progress(0, 0), 0);
}

#[test]
fn completed_list_reports_one_hundred_progress() {
    assert_eq!(progress(4, 4), 100);
}

#[test]
fn partial_progress_stays_below_one_hundred() {
    for (total, watched, expected) in [(3, 1, 33), (100, 99, 99)] {
        assert_eq!(progress(total, watched), expected);
    }
}

#[test]
fn detail_stats_select_next_unwatched_for_cover_media_type() {
    let items = vec![
        item(1, true, Some("/watched.jpg"), "movie"),
        item(2, false, None, "episode"),
        item(3, false, Some("/later.jpg"), "book"),
    ];
    let stats = stats_from_items(&items);
    assert_eq!(stats.total_items, 3);
    assert_eq!(stats.watched_items, 1);
    assert_eq!(stats.progress, 33);
    assert_eq!(stats.next_unwatched.as_ref().unwrap().id, 2);
    assert_eq!(stats.cover_image, None);
    assert_eq!(stats.cover_media_type.as_deref(), Some("episode"));
}

#[test]
fn completed_detail_stats_use_the_first_item_cover() {
    let watched = vec![item(1, true, Some("/first.jpg"), "movie")];
    let completed = stats_from_items(&watched);
    assert_eq!(completed.progress, 100);
    assert!(completed.next_unwatched.is_none());
    assert_eq!(completed.cover_image.as_deref(), Some("/first.jpg"));
}

#[test]
fn summary_builds_cover_from_the_selected_item_without_extra_state() {
    let next = item(2, false, Some("/next.jpg"), "episode");
    let first = item(3, false, None, "book");
    let stats = build_stats(3, 1, SummarySelection::new(Some(next), Some(&first)));
    assert_eq!(stats.progress, 33);
    assert_eq!(stats.cover_image.as_deref(), Some("/next.jpg"));
    assert_eq!(stats.cover_media_type.as_deref(), Some("episode"));
}
