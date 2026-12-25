use crate::common::empty_memory_db;
use janus_v2::{
    Authors, ItemOrderMode, Lineup, MediaType, SeedOutcome, SystemLineupKey, Watchlists,
    addition::{MediaAddition, WatchlistWriteResult, add_provider_media},
    dialog::NewWatchlist,
    integrations::{
        Providers,
        tmdb::{FixtureTransport, TmdbClient},
    },
    read_lineups, seed_preview,
};
use std::sync::Arc;

#[tokio::test]
async fn seed_preview_populates_demo_watchlists_rotation_and_canonical_ids() {
    let database = empty_memory_db().await;
    let SeedOutcome::Seeded(seeded) = seed_preview(&database).await.expect("seed preview") else {
        panic!("expected SeedOutcome::Seeded");
    };
    let seeded_summary: Vec<(&str, usize)> = seeded.iter().map(|entry| (entry.name, entry.item_count)).collect();
    assert_eq!(
        seeded_summary,
        vec![("Marvel Cinematic Universe", 9), ("Star Wars", 7), ("Anime & Manga", 7), ("Reading List", 4)]
    );

    let lists = Watchlists(database);

    let mcu = lists.detail(seeded[0].id).await.expect("read MCU").expect("MCU exists");
    assert_eq!(mcu.watchlist.watchlist.item_order_mode, ItemOrderMode::Release);
    assert_eq!((mcu.watchlist.stats.total_items, mcu.watchlist.stats.watched_items), (9, 6));
    assert!(mcu.items.iter().all(|item| {
        item.media_type == MediaType::Movie
            && item.source == "tmdb"
            && item.custom_rank.is_none()
            && item.authors.is_none()
            && item.poster_path.is_none()
    }));

    let star_wars = lists.detail(seeded[1].id).await.expect("read Star Wars").expect("Star Wars exists");
    assert_eq!((star_wars.watchlist.stats.total_items, star_wars.watchlist.stats.watched_items), (7, 3));

    let anime_manga = lists.detail(seeded[2].id).await.expect("read Anime & Manga").expect("Anime & Manga exists");
    let manga_authors: Vec<(&str, Option<&Authors>)> = anime_manga
        .items
        .iter()
        .filter(|item| item.media_type == MediaType::Manga)
        .map(|item| (item.title.as_str(), item.authors.as_ref()))
        .collect();
    assert_eq!(
        manga_authors,
        vec![
            ("Berserk", Some(&Authors(vec!["Kentaro Miura".to_owned()]))),
            ("Vagabond", Some(&Authors(vec!["Takehiko Inoue".to_owned()]))),
            ("Chainsaw Man", Some(&Authors(vec!["Tatsuki Fujimoto".to_owned()]))),
        ]
    );
    assert!(
        anime_manga
            .items
            .iter()
            .filter(|item| item.media_type == MediaType::Anime)
            .all(|item| item.source == "tmdb" && item.runtime == Some(24) && item.authors.is_none())
    );

    let reading_list = lists.detail(seeded[3].id).await.expect("read Reading List").expect("Reading List exists");
    assert_eq!(reading_list.watchlist.watchlist.item_order_mode, ItemOrderMode::Custom);
    let ranks: Vec<Option<i64>> = reading_list.items.iter().map(|item| item.custom_rank).collect();
    assert_eq!(ranks, vec![Some(1), Some(2), Some(3), Some(4)]);
    assert!(reading_list.items.iter().all(|item| item.media_type == MediaType::Book && item.source == "google_books"));

    let mut positions = Vec::with_capacity(seeded.len());
    for entry in &seeded {
        let record = lists.record(entry.id).await.expect("read record").expect("record exists");
        assert_eq!(record.paused_at, None);
        let position = record.last_watched_at.as_deref().expect("last_watched_at set");
        assert_eq!(record.rotation_entry_position.as_deref(), Some(position));
        positions.push(position.to_owned());
    }
    assert!(
        positions.windows(2).all(|pair| pair[0] < pair[1]),
        "expected strictly increasing timestamps: {positions:?}"
    );

    let lineups = read_lineups(&lists).await.expect("read lineups");
    let eligible_names = |target: SystemLineupKey| -> Vec<&str> {
        lineups
            .iter()
            .find_map(|lineup| match lineup {
                Lineup::System(system) if system.system_key == target => {
                    Some(system.eligible_watchlists.iter().map(|summary| summary.watchlist.name.as_str()).collect())
                }
                _ => None,
            })
            .expect("system lineup present")
    };
    assert_eq!(eligible_names(SystemLineupKey::Movie), vec!["Marvel Cinematic Universe", "Star Wars"]);
    assert_eq!(eligible_names(SystemLineupKey::Comic), vec!["Anime & Manga"]);
    assert_eq!(eligible_names(SystemLineupKey::Book), vec!["Reading List"]);

    for watchlist_id in [seeded[0].id, seeded[1].id] {
        let detail = lists.detail(watchlist_id).await.expect("read movie list").expect("exists");
        assert!(
            detail
                .items
                .iter()
                .all(|item| !item.tmdb_id.is_empty() && item.tmdb_id.bytes().all(|byte| byte.is_ascii_digit()))
        );
    }

    let providers = Providers::tmdb_only(Arc::new(TmdbClient::with_key(
        FixtureTransport::new(vec![]),
        Some("test-key".to_owned()),
    )));
    let duplicate = add_provider_media(
        &lists,
        &providers,
        &MediaAddition::Movie { watchlist_id: seeded[0].id, tmdb_id: 1726, insertion: None },
    )
    .await;
    assert_eq!(duplicate, WatchlistWriteResult::Duplicate { message: "Already in watchlist".to_owned() });
}

#[tokio::test]
async fn seed_preview_skips_when_already_seeded_or_non_empty() {
    let seeded_db = empty_memory_db().await;
    assert!(
        matches!(seed_preview(&seeded_db).await.expect("first seed"), SeedOutcome::Seeded(items) if items.len() == 4)
    );
    assert_eq!(seed_preview(&seeded_db).await.expect("second seed"), SeedOutcome::Skipped { existing_watchlists: 4 });
    let summaries = Watchlists(seeded_db).all_summaries().await.expect("summaries");
    assert_eq!(summaries.len(), 4);
    assert_eq!(summaries.iter().map(|summary| summary.stats.total_items).sum::<i64>(), 27);

    let existing_db = empty_memory_db().await;
    let existing_lists = Watchlists(existing_db.clone());
    existing_lists
        .create_watchlist(NewWatchlist { name: "Existing List".to_owned(), description: None, item_order_mode: None })
        .await
        .expect("create existing watchlist");
    assert_eq!(seed_preview(&existing_db).await.expect("skip seed"), SeedOutcome::Skipped { existing_watchlists: 1 });
    let existing_summaries = existing_lists.all_summaries().await.expect("summaries");
    assert_eq!(existing_summaries.len(), 1);
    assert_eq!(existing_summaries[0].watchlist.name, "Existing List");
}

#[tokio::test]
async fn seed_preview_populates_rich_janus_end_history() {
    use janus_v2::wrapped::{
        POSTER_WALL_PAGE_SIZE, current_local_year, current_seasonal_review_year, load_wrapped_year,
        local_timezone_offset,
    };

    let database = empty_memory_db().await;
    assert!(matches!(seed_preview(&database).await.expect("seed preview"), SeedOutcome::Seeded(_)));

    let offset = local_timezone_offset();
    let review_year = current_seasonal_review_year(offset).unwrap_or_else(|| current_local_year(offset));
    let current = load_wrapped_year(&database, review_year, offset).await.expect("load current wrapped year");
    assert_eq!(current.report.deck_cards.len(), 8, "expected all 8 highlight cards");
    assert!(
        current.report.total_items > POSTER_WALL_PAGE_SIZE,
        "expected paginated poster wall (> {POSTER_WALL_PAGE_SIZE} items), got {}",
        current.report.total_items
    );
    assert_eq!(current.report.mediums.len(), 7, "expected all 7 media types");
    assert!(!current.report.completed_watchlists.is_empty());
    assert!(!current.report.completed_shows.is_empty());
    assert!(current.report.flow.longest_cycle_time.is_some());
    assert!(current.report.flow.rotation.is_some());
    assert!(current.available_years.contains(&review_year) && current.available_years.contains(&(review_year - 1)));

    let prior = load_wrapped_year(&database, review_year - 1, offset).await.expect("load prior wrapped year");
    assert!(prior.report.total_items >= 5);
    assert!(prior.can_freeze);
}
