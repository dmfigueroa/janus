use janus_v2::{
    ItemOrderMode, MediaType, SummarySelection, WatchlistItem, WatchlistLifecycle, WatchlistRecord, WatchlistStats,
    WatchlistSummary, build_stats, progress, stats_from_items,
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
            rotation_entry_position: None,
            last_item_added_at: None,
            paused_at: paused_at.map(str::to_owned),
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
fn summary_progress_and_cover_selection() {
    for (total, watched, expected) in
        [(0, 0, 0), (4, 4, 100), (3, 1, 33), (100, 99, 99), (200, 199, 99), (200, 200, 100)]
    {
        assert_eq!(progress(total, watched), expected);
    }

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

    let completed = stats_from_items(&[item(1, true, Some("/first.jpg"), MediaType::Movie)]);
    assert_eq!(completed.progress, 100);
    assert!(completed.next_unwatched.is_none());
    assert_eq!(completed.cover_image.as_deref(), Some("/first.jpg"));

    let next = item(2, false, Some("/next.jpg"), MediaType::Episode);
    let first = item(3, false, None, MediaType::Book);
    let selected = build_stats(3, 1, SummarySelection::new(Some(next), Some(&first)));
    assert_eq!(selected.progress, 33);
    assert_eq!(selected.cover_image.as_deref(), Some("/next.jpg"));
    assert_eq!(selected.cover_media_type, Some(MediaType::Episode));
}

#[test]
fn lifecycle_classification_and_precedence() {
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

    let empty_paused = summary(0, 0, Some("2024-01-01"));
    assert_eq!(empty_paused.lifecycle(), WatchlistLifecycle::Empty);
    assert!(!empty_paused.eligible());
    assert!(empty_paused.is_paused());

    let completed_paused = summary(200, 200, Some("2024-01-01"));
    assert_eq!(completed_paused.lifecycle(), WatchlistLifecycle::Completed);
    assert!(!completed_paused.eligible());
    assert!(completed_paused.is_paused());
}
