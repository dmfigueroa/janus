use super::*;
use crate::database::entities::{
    consumption_event_type::ConsumptionEventType as EventType, consumption_events::Model as Event,
    media_type::MediaType,
};
use chrono::{FixedOffset, NaiveDate};
use proptest::prelude::*;

fn event(id: i64, event_type: EventType) -> Event {
    let item = matches!(event_type, EventType::ItemWatched | EventType::ItemUnwatched);
    Event {
        id,
        event_type,
        recorded_at: "2026-06-15T12:00:00Z".into(),
        occurred_at: Some("2026-06-15T12:00:00Z".into()),
        compensates_event_id: None,
        watchlist_id: 1,
        watchlist_name: "Favorites".into(),
        item_id: item.then_some(id * 10),
        canonical_work_key: item.then(|| format!("tmdb:movie:{id}")),
        source: item.then(|| "tmdb".into()),
        external_id: item.then(|| id.to_string()),
        media_type: item.then_some(MediaType::Movie),
        title: item.then(|| format!("Work {id}")),
        parent_id: None,
        parent_title: None,
        season: None,
        episode: None,
        poster_path: None,
        release_date: item.then(|| "2015-05-01".into()),
        vote_average: None,
        runtime: item.then_some(120),
        authors: None,
        item_added_at: item.then(|| "2026-01-01T00:00:00Z".into()),
        watchlist_total_items: None,
    }
}

fn watch(id: i64, media: MediaType, key: &str, title: &str, parent: Option<(&str, &str)>, rt: Option<i64>) -> Event {
    let mut e = event(id, EventType::ItemWatched);
    (e.media_type, e.canonical_work_key, e.title, e.runtime) = (Some(media), Some(key.into()), Some(title.into()), rt);
    if let Some((pid, pt)) = parent {
        (e.parent_id, e.parent_title) = (Some(pid.into()), Some(pt.into()));
    }
    e
}

fn project(events: &[Event], intake: &[(String, String)], year: i32, offset: FixedOffset) -> WrappedReport {
    project_year(events, intake, &HashSet::new(), year, offset, WrappedOrigin::Live)
}

#[test]
fn bitemporal_local_timezone_and_back_catalog_bucketing() {
    let (cet, est) = (FixedOffset::east_opt(3600).unwrap(), FixedOffset::west_opt(5 * 3600).unwrap());
    let mut evs =
        [event(1, EventType::ItemWatched), event(2, EventType::ItemWatched), event(3, EventType::ItemWatched)];
    (evs[0].occurred_at, evs[1].occurred_at, evs[2].occurred_at) =
        (Some("2026-12-31T23:30:00Z".into()), Some("2026-01-01T02:00:00Z".into()), None);
    for (y, tz, key, mo) in [
        (2026, cet, "tmdb:movie:2", 1),
        (2027, cet, "tmdb:movie:1", 1),
        (2025, est, "tmdb:movie:2", 12),
        (2026, est, "tmdb:movie:1", 12),
    ] {
        let r = project(&evs, &[], y, tz);
        assert_eq!((r.total_items, r.items[0].canonical_work_key.as_str(), r.items[0].occurred_month), (1, key, mo));
    }
}

#[test]
fn canonical_dedup_media_grain_and_screen_runtime_scoping() {
    let utc = FixedOffset::east_opt(0).unwrap();
    let mut dup = watch(2, MediaType::Movie, "tmdb:movie:1726", "Iron Man", None, Some(126));
    dup.watchlist_id = 2;
    let r = project(
        &[
            watch(1, MediaType::Movie, "tmdb:movie:1726", "Iron Man", None, Some(126)),
            dup,
            watch(3, MediaType::Episode, "tmdb:ep:1", "Ep 1", Some(("s1", "Severance")), Some(55)),
            watch(4, MediaType::Episode, "tmdb:ep:2", "Ep 2", Some(("s1", "Severance")), Some(50)),
            watch(5, MediaType::Comic, "cv:1", "Issue 1", Some(("v1", "Saga")), Some(999)),
            watch(6, MediaType::Comic, "cv:2", "Issue 2", Some(("v1", "Saga")), None),
            watch(7, MediaType::Book, "gb:1", "Dune", None, Some(400)),
            watch(8, MediaType::Game, "rawg:1", "Hades", None, Some(600)),
        ],
        &[],
        2026,
        utc,
    );
    let stat = |k| r.mediums.iter().find(|m| m.media_type == k).unwrap();
    let (ep, cm) = (stat(MediaType::Episode), stat(MediaType::Comic));
    assert_eq!((r.total_items, r.screen_runtime_minutes, stat(MediaType::Movie).units), (7, 231, 1));
    assert_eq!(
        (ep.units, ep.distinct_parents, cm.units, cm.distinct_parents, cm.runtime_minutes),
        (2, Some(1), 2, Some(1), None)
    );
    assert_eq!((stat(MediaType::Book).units, stat(MediaType::Game).units), (1, 1));
}

#[test]
fn compensating_events_retract_watches_skips_and_completions() {
    let utc = FixedOffset::east_opt(0).unwrap();
    let mut evs = [
        event(1, EventType::ItemWatched),
        event(2, EventType::ItemUnwatched),
        event(3, EventType::WatchlistSkipped),
        event(4, EventType::WatchlistSkipUndone),
        event(5, EventType::WatchlistCompleted),
        event(6, EventType::WatchlistUncompleted),
    ];
    (evs[1].compensates_event_id, evs[3].compensates_event_id, evs[5].compensates_event_id) =
        (Some(1), Some(3), Some(5));
    let r = project(&evs, &[], 2026, utc);
    assert_eq!(
        (r.total_items, r.completed_watchlists.len(), r.deck_cards.len(), r.flow.rotation.is_none()),
        (0, 0, 0, true)
    );
}

#[test]
fn sparse_categories_omitted_and_rich_year_yields_5_to_8_cards() {
    let utc = FixedOffset::east_opt(0).unwrap();
    let mut single = event(1, EventType::ItemWatched);
    (single.release_date, single.runtime, single.item_added_at) = (None, None, Some("2026-06-15T10:00:00Z".into()));
    let sparse = project(&[single, event(2, EventType::WatchlistSkipped)], &[], 2026, utc);
    use HighlightDeckCard::*;
    for omitted in [MonthlyCadence, ErasByReleaseDate, LongestCycleTime, RotationPulse] {
        assert!(!sparse.deck_cards.contains(&omitted));
    }
    let movie = |id, key, title, rt, occ: &str, add: &str, rel: &str| {
        let mut e = watch(id, MediaType::Movie, key, title, None, Some(rt));
        (e.occurred_at, e.item_added_at, e.release_date) = (Some(occ.into()), Some(add.into()), Some(rel.into()));
        e
    };
    let (mut p, mut res, mut done) = (
        event(15, EventType::WatchlistPaused),
        event(16, EventType::WatchlistResumed),
        event(17, EventType::WatchlistCompleted),
    );
    (p.occurred_at, res.occurred_at, done.occurred_at, done.watchlist_total_items) = (
        Some("2026-03-01T10:00:00Z".into()),
        Some("2026-04-01T10:00:00Z".into()),
        Some("2026-05-20T20:00:00Z".into()),
        Some(3),
    );
    let rich = project(
        &[
            movie(10, "m:10", "Star Wars", 121, "2026-02-10T20:00:00Z", "2024-01-01T00:00:00Z", "1977-05-25"),
            movie(11, "m:11", "Inception", 148, "2026-05-12T20:00:00Z", "2026-01-01T00:00:00Z", "2010-07-16"),
            movie(12, "m:12", "Dune: Part Two", 166, "2026-05-20T20:00:00Z", "2026-01-01T00:00:00Z", "2024-03-01"),
            event(13, EventType::WatchlistSkipped),
            event(14, EventType::WatchlistSkipped),
            p,
            res,
            done,
        ],
        &[("m:99".into(), "2026-04-05T00:00:00Z".into())],
        2026,
        utc,
    );
    let rot = rich.flow.rotation.as_ref().unwrap();
    assert_eq!(
        (rich.deck_cards.len(), rich.flow.longest_cycle_time.as_ref().unwrap().item.title.as_str()),
        (8, "Star Wars")
    );
    assert_eq!((rot.longest_pause.as_ref().unwrap().1, rot.comeback_watchlist.as_deref()), (31, Some("Favorites")));
}

#[test]
fn seasonal_review_window_matches_dec_15_through_jan_15() {
    use crate::features::wrapped::seasonal_review_year;
    let date = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
    assert_eq!(seasonal_review_year(date(2026, 12, 14)), None);
    assert_eq!(seasonal_review_year(date(2026, 12, 15)), Some(2026));
    assert_eq!(seasonal_review_year(date(2026, 12, 31)), Some(2026));
    assert_eq!(seasonal_review_year(date(2027, 1, 1)), Some(2026));
    assert_eq!(seasonal_review_year(date(2027, 1, 15)), Some(2026));
    assert_eq!(seasonal_review_year(date(2027, 1, 16)), None);
    assert_eq!(seasonal_review_year(date(2026, 7, 1)), None);
}

#[test]
fn wall_pagination_clamps_bounds_and_computes_remaining() {
    let empty: Vec<i32> = Vec::new();
    let (slice, meta) = WallPagination::paginate(&empty, 3, 48);
    assert!(slice.is_empty());
    assert_eq!((meta.page, meta.total_pages, meta.has_more, meta.next_page, meta.remaining()), (1, 1, false, None, 0));

    let items: Vec<usize> = (1..=55).collect();
    let (p1, m1) = WallPagination::paginate(&items, 0, 48);
    assert_eq!((p1.len(), p1[0], *p1.last().unwrap()), (48, 1, 48));
    assert_eq!((m1.page, m1.total_pages, m1.next_page, m1.previous_page(), m1.remaining()), (1, 2, Some(2), None, 7));

    let (p2, m2) = WallPagination::paginate(&items, 99, 48);
    assert_eq!((p2.len(), p2[0], *p2.last().unwrap()), (7, 49, 55));
    assert_eq!((m2.page, m2.total_pages, m2.next_page, m2.previous_page(), m2.remaining()), (2, 2, None, Some(1), 0));
}

proptest! {
    #[test]
    fn net_backlog_delta_and_screen_runtime_invariants(movies in 0_usize..8, books in 0_usize..8, extra_intake in 0_usize..10) {
        let utc = FixedOffset::east_opt(0).unwrap();
        let make = |id: usize, m: MediaType, p: &str, rt: i64| {
            let mut e = watch(id as i64, m, &format!("{p}:{id}"), p, None, Some(rt));
            e.item_added_at = Some("2025-01-01T00:00:00Z".into());
            e
        };
        let evs: Vec<_> = (0..movies).map(|i| make(i + 1, MediaType::Movie, "m", 100))
            .chain((0..books).map(|i| make(movies + i + 1, MediaType::Book, "b", 500))).collect();
        let intake: Vec<_> = (0..extra_intake).map(|i| (format!("g:{i}"), "2026-03-01T00:00:00Z".into())).collect();
        let r = project(&evs, &intake, 2026, utc);
        prop_assert_eq!(r.flow.net_backlog_delta, r.flow.intake_count as i64 - r.flow.throughput_count as i64);
        prop_assert_eq!(r.screen_runtime_minutes, (movies as i64) * 100);
    }
}

#[test]
fn fast_timestamp_parser_handles_rfc3339_sqlite_offsets_and_dates() {
    let cases = [
        ("2026-06-15T18:30:45Z", 2026, 6, 15),
        ("2026-06-15T18:30:45.123Z", 2026, 6, 15),
        ("2026-06-15 18:30:45", 2026, 6, 15),
        ("2026-06-15 18:30:45.987654", 2026, 6, 15),
        ("2026-01-01T01:00:00+02:00", 2025, 12, 31),
        ("2026-03-04", 2026, 3, 4),
    ];
    for (raw, y, m, d) in cases {
        let parsed = parse_utc_timestamp(raw).expect(raw);
        assert_eq!((parsed.year(), parsed.month(), parsed.day()), (y, m, d), "case {raw}");
    }
    assert!(parse_utc_timestamp("not-a-date").is_none());
    assert!(parse_utc_timestamp("2026-06-15T18:30:45.Z").is_none());
}

#[test]
fn legacy_compensation_fallback_matches_most_recent_open_event() {
    let utc = FixedOffset::east_opt(0).unwrap();
    let mut w1 = watch(1, MediaType::Movie, "tmdb:movie:1", "First Watch", None, Some(100));
    let mut w2 = watch(2, MediaType::Movie, "tmdb:movie:1", "Second Watch", None, Some(100));
    let mut unwatch = event(3, EventType::ItemUnwatched);
    (w1.item_id, w2.item_id, unwatch.item_id) = (Some(10), Some(10), Some(10));
    unwatch.canonical_work_key = Some("tmdb:movie:1".into());
    unwatch.compensates_event_id = None;

    let report = project(&[w1, w2, unwatch], &[], 2026, utc);
    assert_eq!(report.total_items, 1);
    assert_eq!(report.items[0].title, "First Watch");
}
