use super::*;
use crate::database::entities::{
    consumption_event_type::ConsumptionEventType, consumption_events, media_type::MediaType,
};
use chrono::FixedOffset;
use proptest::prelude::*;

fn base_event(id: i64, event_type: ConsumptionEventType) -> consumption_events::Model {
    consumption_events::Model {
        id,
        event_type,
        recorded_at: "2026-06-15T12:00:00.000Z".into(),
        occurred_at: Some("2026-06-15T12:00:00.000Z".into()),
        compensates_event_id: None,
        watchlist_id: 1,
        watchlist_name: "Favorites".into(),
        item_id: Some(id * 10),
        canonical_work_key: Some(format!("tmdb:movie:{id}")),
        source: Some("tmdb".into()),
        external_id: Some(id.to_string()),
        media_type: Some(MediaType::Movie),
        title: Some(format!("Work {id}")),
        parent_id: None,
        parent_title: None,
        season: None,
        episode: None,
        poster_path: None,
        release_date: Some("2015-05-01".into()),
        vote_average: None,
        runtime: Some(120),
        authors: None,
        item_added_at: Some("2026-01-01T00:00:00.000Z".into()),
        watchlist_total_items: None,
    }
}

#[test]
fn bitemporal_local_timezone_and_back_catalog_bucketing() {
    let utc_plus_1 = FixedOffset::east_opt(3600).unwrap();
    let utc_minus_5 = FixedOffset::west_opt(5 * 3600).unwrap();

    let mut late_dec_2026 = base_event(1, ConsumptionEventType::ItemWatched);
    late_dec_2026.occurred_at = Some("2026-12-31T23:30:00Z".into());

    let mut early_jan_2026 = base_event(2, ConsumptionEventType::ItemWatched);
    early_jan_2026.occurred_at = Some("2026-01-01T02:00:00Z".into());

    let mut back_catalog = base_event(3, ConsumptionEventType::ItemWatched);
    back_catalog.recorded_at = "2026-07-01T12:00:00Z".into();
    back_catalog.occurred_at = None;

    let events = vec![late_dec_2026, early_jan_2026, back_catalog];

    let cet_2026 = project_year(&events, &[], &[], 2026, utc_plus_1, WrappedOrigin::Live);
    let cet_2027 = project_year(&events, &[], &[], 2027, utc_plus_1, WrappedOrigin::Live);
    assert_eq!(cet_2026.grain.total_items, 1);
    assert_eq!(cet_2026.items[0].event_id, 2);
    assert_eq!(cet_2027.grain.total_items, 1);
    assert_eq!(cet_2027.items[0].event_id, 1);
    assert_eq!(cet_2027.items[0].occurred_month, 1);

    let est_2025 = project_year(&events, &[], &[], 2025, utc_minus_5, WrappedOrigin::Live);
    let est_2026 = project_year(&events, &[], &[], 2026, utc_minus_5, WrappedOrigin::Live);
    assert_eq!(est_2025.grain.total_items, 1);
    assert_eq!(est_2025.items[0].event_id, 2);
    assert_eq!(est_2025.items[0].occurred_month, 12);
    assert_eq!(est_2026.grain.total_items, 1);
    assert_eq!(est_2026.items[0].event_id, 1);
}

#[test]
fn canonical_dedup_media_grain_and_screen_runtime_scoping() {
    let utc = FixedOffset::east_opt(0).unwrap();

    let mut movie_list_a = base_event(1, ConsumptionEventType::ItemWatched);
    movie_list_a.canonical_work_key = Some("tmdb:movie:1726".into());
    movie_list_a.title = Some("Iron Man".into());
    movie_list_a.runtime = Some(126);

    let mut movie_list_b = base_event(2, ConsumptionEventType::ItemWatched);
    movie_list_b.watchlist_id = 2;
    movie_list_b.watchlist_name = "Rewatch".into();
    movie_list_b.canonical_work_key = Some("tmdb:movie:1726".into());
    movie_list_b.title = Some("Iron Man".into());
    movie_list_b.runtime = Some(126);

    let mut ep1 = base_event(3, ConsumptionEventType::ItemWatched);
    ep1.media_type = Some(MediaType::Episode);
    ep1.canonical_work_key = Some("tmdb:episode:101".into());
    ep1.parent_id = Some("show-1".into());
    ep1.parent_title = Some("Severance".into());
    ep1.season = Some(1);
    ep1.episode = Some("1".into());
    ep1.runtime = Some(55);

    let mut ep2 = base_event(4, ConsumptionEventType::ItemWatched);
    ep2.media_type = Some(MediaType::Episode);
    ep2.canonical_work_key = Some("tmdb:episode:102".into());
    ep2.parent_id = Some("show-1".into());
    ep2.parent_title = Some("Severance".into());
    ep2.season = Some(1);
    ep2.episode = Some("2".into());
    ep2.runtime = Some(50);

    let mut comic1 = base_event(5, ConsumptionEventType::ItemWatched);
    comic1.media_type = Some(MediaType::Comic);
    comic1.canonical_work_key = Some("comicvine:comic:501".into());
    comic1.parent_id = Some("vol-1".into());
    comic1.parent_title = Some("Saga".into());
    comic1.episode = Some("1".into());
    comic1.runtime = Some(999); // Must NOT count toward screen runtime!

    let mut comic2 = base_event(6, ConsumptionEventType::ItemWatched);
    comic2.media_type = Some(MediaType::Comic);
    comic2.canonical_work_key = Some("comicvine:comic:502".into());
    comic2.parent_id = Some("vol-1".into());
    comic2.parent_title = Some("Saga".into());
    comic2.episode = Some("2".into());
    comic2.runtime = None;

    let mut book = base_event(7, ConsumptionEventType::ItemWatched);
    book.media_type = Some(MediaType::Book);
    book.canonical_work_key = Some("google_books:book:b1".into());
    book.title = Some("Dune".into());
    book.runtime = Some(400); // Must NOT count toward screen runtime!

    let mut game = base_event(8, ConsumptionEventType::ItemWatched);
    game.media_type = Some(MediaType::Game);
    game.canonical_work_key = Some("rawg:game:g1".into());
    game.title = Some("Hades".into());
    game.runtime = Some(600); // Must NOT count toward screen runtime!

    let report = project_year(
        &[movie_list_a, movie_list_b, ep1, ep2, comic1, comic2, book, game],
        &[],
        &[],
        2026,
        utc,
        WrappedOrigin::Live,
    );

    assert_eq!(report.grain.total_items, 7);
    assert_eq!(report.grain.movies, 1);
    assert_eq!(report.grain.episodes, 2);
    assert_eq!(report.grain.distinct_shows, 1);
    assert_eq!(report.grain.comic_issues, 2);
    assert_eq!(report.grain.distinct_volumes, 1);
    assert_eq!(report.grain.books, 1);
    assert_eq!(report.grain.games, 1);
    assert_eq!(report.grain.screen_runtime_minutes, 126 + 55 + 50);
    assert_eq!(report.grain.screen_runtime_items, 3);
}

#[test]
fn compensating_events_retract_watches_skips_and_completions() {
    let utc = FixedOffset::east_opt(0).unwrap();
    let watched = base_event(1, ConsumptionEventType::ItemWatched);
    let mut unwatched = base_event(2, ConsumptionEventType::ItemUnwatched);
    unwatched.compensates_event_id = Some(1);

    let mut skipped = base_event(3, ConsumptionEventType::WatchlistSkipped);
    skipped.media_type = None;
    let mut unskipped = base_event(4, ConsumptionEventType::WatchlistSkipUndone);
    unskipped.media_type = None;
    unskipped.compensates_event_id = Some(3);

    let mut completed = base_event(5, ConsumptionEventType::WatchlistCompleted);
    completed.media_type = None;
    completed.watchlist_total_items = Some(3);
    let mut uncompleted = base_event(6, ConsumptionEventType::WatchlistUncompleted);
    uncompleted.media_type = None;
    uncompleted.compensates_event_id = Some(5);

    let report = project_year(
        &[watched, unwatched, skipped, unskipped, completed, uncompleted],
        &[],
        &[],
        2026,
        utc,
        WrappedOrigin::Live,
    );
    assert_eq!(report.grain.total_items, 0);
    assert!(report.completed_watchlists.is_empty());
    assert!(report.flow.rotation.is_none());
    assert!(report.deck_cards.is_empty());
}

#[test]
fn sparse_categories_below_threshold_are_omitted_and_rich_year_yields_5_to_8_cards() {
    let utc = FixedOffset::east_opt(0).unwrap();

    // Sparse year: 1 movie with no release date, same-day add, 1 skip -> minimal cards, sparse ones omitted.
    let mut single = base_event(1, ConsumptionEventType::ItemWatched);
    single.release_date = None;
    single.runtime = None;
    single.item_added_at = Some("2026-06-15T10:00:00Z".into());
    let mut single_skip = base_event(2, ConsumptionEventType::WatchlistSkipped);
    single_skip.media_type = None;
    let sparse = project_year(&[single, single_skip], &[], &[], 2026, utc, WrappedOrigin::Live);
    assert!(!sparse.deck_cards.contains(&HighlightDeckCard::MonthlyCadence));
    assert!(!sparse.deck_cards.contains(&HighlightDeckCard::ErasByReleaseDate));
    assert!(!sparse.deck_cards.contains(&HighlightDeckCard::LongestCycleTime));
    assert!(!sparse.deck_cards.contains(&HighlightDeckCard::RotationPulse));

    // Rich year: spans multiple months, eras, completed watchlist, cycle time, skips & pauses -> all 8 cards!
    let mut m1 = base_event(10, ConsumptionEventType::ItemWatched);
    m1.occurred_at = Some("2026-02-10T20:00:00Z".into());
    m1.item_added_at = Some("2024-01-01T00:00:00Z".into());
    m1.release_date = Some("1977-05-25".into());
    m1.title = Some("Star Wars".into());

    let mut m2 = base_event(11, ConsumptionEventType::ItemWatched);
    m2.occurred_at = Some("2026-05-12T20:00:00Z".into());
    m2.release_date = Some("2010-07-16".into());
    m2.title = Some("Inception".into());

    let mut m3 = base_event(12, ConsumptionEventType::ItemWatched);
    m3.occurred_at = Some("2026-05-20T20:00:00Z".into());
    m3.release_date = Some("2024-03-01".into());
    m3.title = Some("Dune: Part Two".into());

    let mut skip1 = base_event(13, ConsumptionEventType::WatchlistSkipped);
    skip1.media_type = None;
    let mut skip2 = base_event(14, ConsumptionEventType::WatchlistSkipped);
    skip2.media_type = None;
    let mut paused = base_event(15, ConsumptionEventType::WatchlistPaused);
    paused.media_type = None;
    paused.occurred_at = Some("2026-03-01T10:00:00Z".into());
    let mut resumed = base_event(16, ConsumptionEventType::WatchlistResumed);
    resumed.media_type = None;
    resumed.occurred_at = Some("2026-04-01T10:00:00Z".into());
    let mut completed = base_event(17, ConsumptionEventType::WatchlistCompleted);
    completed.media_type = None;
    completed.occurred_at = Some("2026-05-20T20:00:00Z".into());
    completed.watchlist_total_items = Some(3);

    let intake = vec![
        IntakeWork {
            canonical_work_key: "tmdb:movie:11".into(),
            media_type: MediaType::Movie,
            added_at: "2026-01-05T00:00:00Z".into(),
        },
        IntakeWork {
            canonical_work_key: "tmdb:movie:99".into(),
            media_type: MediaType::Movie,
            added_at: "2026-04-05T00:00:00Z".into(),
        },
    ];
    let rich = project_year(
        &[m1, m2, m3, skip1, skip2, paused, resumed, completed],
        &intake,
        &[],
        2026,
        utc,
        WrappedOrigin::Live,
    );
    assert!((5..=8).contains(&rich.deck_cards.len()), "got {} cards: {:?}", rich.deck_cards.len(), rich.deck_cards);
    assert_eq!(rich.deck_cards.len(), 8);
    assert_eq!(rich.flow.longest_cycle_time.as_ref().unwrap().title, "Star Wars");
    assert!(rich.flow.longest_cycle_time.as_ref().unwrap().cycle_days > 700);
    assert_eq!(rich.flow.rotation.as_ref().unwrap().total_skips, 2);
    assert_eq!(rich.flow.rotation.as_ref().unwrap().longest_pause.as_ref().unwrap().days, 31);
    assert_eq!(rich.flow.rotation.as_ref().unwrap().comeback_watchlist.as_deref(), Some("Favorites"));
}

proptest! {
    #[test]
    fn net_backlog_delta_matches_intake_minus_throughput_and_runtime_scopes_to_screen(
        movies in 0_usize..8,
        books in 0_usize..8,
        extra_intake in 0_usize..10,
    ) {
        let utc = FixedOffset::east_opt(0).unwrap();
        let mut events = Vec::new();
        let mut id = 1_i64;
        for idx in 0..movies {
            let mut event = base_event(id, ConsumptionEventType::ItemWatched);
            event.canonical_work_key = Some(format!("tmdb:movie:{idx}"));
            event.media_type = Some(MediaType::Movie);
            event.runtime = Some(100);
            event.item_added_at = Some("2025-01-01T00:00:00Z".into());
            events.push(event);
            id += 1;
        }
        for idx in 0..books {
            let mut event = base_event(id, ConsumptionEventType::ItemWatched);
            event.canonical_work_key = Some(format!("google_books:book:{idx}"));
            event.media_type = Some(MediaType::Book);
            event.runtime = Some(500);
            event.item_added_at = Some("2025-01-01T00:00:00Z".into());
            events.push(event);
            id += 1;
        }
        let intake: Vec<IntakeWork> = (0..extra_intake)
            .map(|idx| IntakeWork {
                canonical_work_key: format!("rawg:game:{idx}"),
                media_type: MediaType::Game,
                added_at: "2026-03-01T00:00:00Z".into(),
            })
            .collect();
        let report = project_year(&events, &intake, &[], 2026, utc, WrappedOrigin::Live);
        prop_assert_eq!(report.flow.net_backlog_delta, report.flow.intake_count as i64 - report.flow.throughput_count as i64);
        prop_assert_eq!(report.grain.screen_runtime_minutes, (movies as i64) * 100);
    }
}
