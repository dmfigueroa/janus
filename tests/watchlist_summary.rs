use janus_v2::{
    ItemOrderMode, MediaType, SummarySelection, WatchlistItem, WatchlistLifecycle, WatchlistRecord,
    WatchlistStats, WatchlistSummary, build_stats, progress, stats_from_items,
};

fn item(id: i64, watched: bool, poster: Option<&str>, media: MediaType) -> WatchlistItem {
    WatchlistItem {
        id,
        watchlist_id: 1,
        tmdb_id: format!("tmdb-{id}"),
        source: "tmdb".into(),
        media_type: media,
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

fn summary(total_items: i64, watched_items: i64, paused_at: Option<&str>) -> WatchlistSummary {
    WatchlistSummary {
        watchlist: WatchlistRecord {
            id: 1,
            name: "List".into(),
            description: None,
            item_order_mode: ItemOrderMode::Release,
            created_at: "2020-01-01 00:00:00".into(),
            updated_at: None,
            last_watched_at: None,
            last_item_added_at: None,
            paused_at: paused_at.map(str::to_owned),
            rotation_entry_position: None,
        },
        stats: WatchlistStats {
            total_items,
            watched_items,
            progress: progress(total_items, watched_items),
            next_unwatched: None,
            cover_image: None,
            cover_media_type: None,
        },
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
        item(1, true, Some("/watched.jpg"), MediaType::Movie),
        item(2, false, None, MediaType::Episode),
        item(3, false, Some("/later.jpg"), MediaType::Book),
    ];
    let stats = stats_from_items(&items);
    assert_eq!(stats.total_items, 3);
    assert_eq!(stats.watched_items, 1);
    assert_eq!(stats.progress, 33);
    assert_eq!(stats.next_unwatched.as_ref().unwrap().id, 2);
    assert_eq!(stats.cover_image, None);
    assert_eq!(stats.cover_media_type, Some(MediaType::Episode));
}

#[test]
fn completed_detail_stats_use_the_first_item_cover() {
    let watched = vec![item(1, true, Some("/first.jpg"), MediaType::Movie)];
    let completed = stats_from_items(&watched);
    assert_eq!(completed.progress, 100);
    assert!(completed.next_unwatched.is_none());
    assert_eq!(completed.cover_image.as_deref(), Some("/first.jpg"));
}

#[test]
fn summary_builds_cover_from_the_selected_item_without_extra_state() {
    let next = item(2, false, Some("/next.jpg"), MediaType::Episode);
    let first = item(3, false, None, MediaType::Book);
    let stats = build_stats(3, 1, SummarySelection::new(Some(next), Some(&first)));
    assert_eq!(stats.progress, 33);
    assert_eq!(stats.cover_image.as_deref(), Some("/next.jpg"));
    assert_eq!(stats.cover_media_type, Some(MediaType::Episode));
}

#[test]
fn lifecycle_classifies_empty_completed_paused_and_rotation() {
    let empty = summary(0, 0, None);
    assert_eq!(empty.lifecycle(), WatchlistLifecycle::Empty);
    assert!(!empty.eligible());
    let completed = summary(200, 200, None);
    assert_eq!(completed.lifecycle(), WatchlistLifecycle::Completed);
    assert!(!completed.eligible());
    let paused = summary(200, 199, Some("2024-01-01"));
    assert_eq!(paused.lifecycle(), WatchlistLifecycle::Paused);
    assert!(!paused.eligible());
    let rotation = summary(200, 199, None);
    assert_eq!(rotation.lifecycle(), WatchlistLifecycle::Rotation);
    assert!(rotation.eligible());
    assert_eq!(progress(200, 199), 99);
    assert_eq!(progress(200, 200), 100);
}

#[test]
fn lifecycle_empty_and_completed_win_over_paused() {
    let empty = summary(0, 0, Some("2024-01-01"));
    assert_eq!(empty.lifecycle(), WatchlistLifecycle::Empty);
    assert!(!empty.eligible());
    assert!(empty.is_paused());
    let completed = summary(200, 200, Some("2024-01-01"));
    assert_eq!(completed.lifecycle(), WatchlistLifecycle::Completed);
    assert!(!completed.eligible());
    assert!(completed.is_paused());
}
