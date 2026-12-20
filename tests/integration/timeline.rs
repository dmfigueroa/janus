use janus_v2::{
    ItemOrderMode, MediaType, TimelineFilters, TimelineMode, TimelineView, WatchlistDetail,
    WatchlistItem, WatchlistRecord, WatchlistStats, WatchlistSummary,
};

fn item(id: i64, title: &str, release_date: Option<&str>, watched: bool) -> WatchlistItem {
    WatchlistItem {
        id,
        watchlist_id: 1,
        tmdb_id: format!("tmdb-{id}"),
        source: "tmdb".into(),
        media_type: MediaType::Movie,
        title: title.into(),
        parent_id: None,
        parent_title: None,
        season: None,
        episode: None,
        poster_path: None,
        release_date: release_date.map(str::to_owned),
        vote_average: None,
        runtime: None,
        custom_rank: None,
        is_watched: watched,
        authors: None,
        added_at: "2020-01-01 00:00:00".into(),
    }
}

fn detail(mode: ItemOrderMode, items: Vec<WatchlistItem>) -> WatchlistDetail {
    let watched_items = items.iter().map(|row| i64::from(row.is_watched)).sum();
    WatchlistDetail {
        watchlist: WatchlistSummary {
            watchlist: WatchlistRecord {
                id: 1,
                name: "Watchlist".into(),
                description: Some("Description".into()),
                item_order_mode: mode,
                created_at: "2020-01-01 00:00:00".into(),
                updated_at: None,
                last_watched_at: None,
                rotation_entry_position: None,
                last_item_added_at: None,
                paused_at: None,
            },
            stats: WatchlistStats {
                total_items: items.iter().map(|_| 1_i64).sum(),
                watched_items,
                progress: 0,
                next_unwatched: None,
                cover_image: None,
                cover_media_type: None,
            },
        },
        items,
        order_token: "sha256:test".into(),
    }
}

fn fragment(view: &TimelineView) -> String {
    view.render_fragment("Order saved.").unwrap()
}

fn view(mode: ItemOrderMode, items: Vec<WatchlistItem>, filters: &TimelineFilters) -> TimelineView {
    TimelineView::new(&detail(mode, items), filters)
}

#[test]
fn release_order_page_shows_each_year_heading_once_including_tba() {
    let html = view(
        ItemOrderMode::Release,
        vec![
            item(1, "First", Some("2020-01-02"), false),
            item(2, "Second", Some("2020-02-02"), true),
            item(3, "Undated", None, false),
            item(4, "Older", Some("2019-05-01"), false),
        ],
        &TimelineFilters::default(),
    )
    .render_page()
    .unwrap();
    assert_eq!(html.matches("<h2>2020</h2>").count(), 1, "{html}");
    assert!(html.contains("<h2>TBA</h2>"), "{html}");
    assert!(html.contains("<h2>2019</h2>"), "{html}");
}

#[test]
fn release_order_formats_dated_item_as_month_day() {
    let html = view(
        ItemOrderMode::Release,
        vec![item(1, "First", Some("2020-01-02"), false)],
        &TimelineFilters::default(),
    )
    .render_page()
    .unwrap();
    assert!(html.contains("<span>January 2</span>"), "{html}");
}

#[test]
fn custom_order_collapses_consecutive_watched_items_across_years() {
    let html = fragment(&view(
        ItemOrderMode::Custom,
        vec![
            item(1, "First", Some("2020-01-02"), true),
            item(2, "Second", Some("2021-02-02"), true),
            item(3, "Third", None, true),
            item(4, "Fourth", Some("2018-03-03"), false),
        ],
        &TimelineFilters::default(),
    ));
    assert_eq!(html.matches("class=\"watched-run\"").count(), 1);
    assert!(html.contains("3 watched items hidden"), "{html}");
    assert!(!html.contains("<article data-item-id=\"1\""), "{html}");
    assert!(!html.contains("<article data-item-id=\"2\""), "{html}");
    assert!(!html.contains("<article data-item-id=\"3\""), "{html}");
    assert!(html.contains("<article data-item-id=\"4\""), "{html}");
    assert!(html.contains("class=\"watched-run-loading\""), "{html}");
    assert!(
        html.contains("hx-get=\"/watchlists/1/watched-run?start=1&amp;query=\""),
        "{html}"
    );
    assert!(
        html.contains(
            "hx-trigger=\"toggle[this.open && !!this.querySelector('.watched-run-loading')]\""
        ),
        "{html}"
    );
    assert!(html.contains("data-watched-run-ids=\"1,2,3\""), "{html}");
}

#[test]
fn custom_order_omits_year_headings() {
    let html = fragment(&view(
        ItemOrderMode::Custom,
        vec![
            item(1, "First", Some("2020-01-02"), true),
            item(2, "Second", Some("2021-02-02"), false),
        ],
        &TimelineFilters::default(),
    ));
    assert!(!html.contains("<h2>"), "{html}");
}

#[test]
fn custom_order_preserves_item_id_sequence_in_markup() {
    let html = fragment(&view(
        ItemOrderMode::Custom,
        vec![
            item(1, "First", Some("2020-01-02"), true),
            item(2, "Second", Some("2021-02-02"), true),
            item(3, "Third", None, true),
            item(4, "Fourth", Some("2018-03-03"), false),
        ],
        &TimelineFilters::new("", false),
    ));
    let first = html.find("data-item-id=\"1\"").expect("{html} missing 1");
    let second = html.find("data-item-id=\"2\"").expect("{html} missing 2");
    let third = html.find("data-item-id=\"3\"").expect("{html} missing 3");
    let fourth = html.find("data-item-id=\"4\"").expect("{html} missing 4");
    assert!(first < second && second < third && third < fourth, "{html}");
}

#[test]
fn release_order_folds_adjacent_watched_years_into_one_span() {
    let html = fragment(&view(
        ItemOrderMode::Release,
        vec![
            item(1, "A New Hope", Some("1977-05-25"), true),
            item(2, "Empire Strikes Back", Some("1980-05-21"), true),
            item(3, "Return of the Jedi", Some("1983-05-25"), true),
            item(4, "Ambush", Some("2008-10-03"), true),
            item(5, "Rising Malevolence", Some("2008-10-03"), false),
        ],
        &TimelineFilters::default(),
    ));
    assert_eq!(
        html.matches("class=\"watched-run is-span\"").count(),
        1,
        "{html}"
    );
    assert!(html.contains("data-watched-run-ids=\"1,2,3,4\""), "{html}");
    assert!(
        html.contains("<span class=\"watched-run-range\">1977–2008</span>"),
        "{html}"
    );
    assert!(
        html.contains("<span class=\"watched-run-count\">4 watched</span>"),
        "{html}"
    );
    assert!(
        html.contains("<span class=\"watched-run-years\">· 4 years</span>"),
        "{html}"
    );
    assert!(html.contains("A New Hope → Ambush"), "{html}");
    assert!(!html.contains("<h2>1977</h2>"), "{html}");
    assert!(!html.contains("<h2>1980</h2>"), "{html}");
    assert!(html.contains("<h2>2008</h2>"), "{html}");
    assert_eq!(html.matches("<article").count(), 1, "{html}");
}

#[test]
fn release_order_keeps_same_year_interior_watched_run_inside_year_group() {
    let html = fragment(&view(
        ItemOrderMode::Release,
        vec![
            item(1, "First", Some("2020-01-02"), false),
            item(2, "Middle Watched", Some("2020-02-02"), true),
            item(3, "Last", Some("2020-03-02"), false),
        ],
        &TimelineFilters::default(),
    ));
    assert_eq!(html.matches("<h2>2020</h2>").count(), 1, "{html}");
    assert_eq!(html.matches("class=\"watched-run\"").count(), 1, "{html}");
    assert!(!html.contains("class=\"watched-run is-span\""), "{html}");
}

#[test]
fn eager_release_span_renders_sub_year_rail_continuation_hint_and_collapse_footer() {
    let filters = TimelineFilters {
        focus: Some(2),
        ..TimelineFilters::default()
    };
    let html = fragment(&view(
        ItemOrderMode::Release,
        vec![
            item(1, "A New Hope", Some("1977-05-25"), true),
            item(2, "Empire Strikes Back", Some("1980-05-21"), true),
            item(3, "Return of the Jedi", Some("1983-05-25"), true),
            item(4, "Ambush", Some("2008-10-03"), true),
            item(5, "Rising Malevolence", Some("2008-10-03"), false),
        ],
        &filters,
    ));
    assert!(html.contains("<div class=\"watched-run-rail\">"), "{html}");
    assert!(
        html.contains("<span class=\"watched-run-subyear\">1977</span>"),
        "{html}"
    );
    assert!(
        html.contains("<span class=\"watched-run-subyear\">2008</span>"),
        "{html}"
    );
    assert!(
        html.contains("<span class=\"watched-run-subyear-hint\">unwatched below</span>"),
        "{html}"
    );
    assert!(html.contains("data-watched-run-collapse"), "{html}");
    assert!(html.contains("Collapse 1977–2008"), "{html}");
}

#[test]
fn focused_watched_item_opens_only_its_watched_run_eagerly() {
    let filters = TimelineFilters {
        focus: Some(2),
        ..TimelineFilters::default()
    };
    let html = fragment(&view(
        ItemOrderMode::Custom,
        vec![
            item(1, "First Watched", Some("2020-01-02"), true),
            item(2, "Focused Watched", Some("2020-02-02"), true),
            item(3, "Unwatched", Some("2020-03-02"), false),
            item(4, "Later Watched", Some("2020-04-02"), true),
        ],
        &filters,
    ));
    assert_eq!(html.matches("class=\"watched-run\"").count(), 2, "{html}");
    assert!(html.contains("<article data-item-id=\"1\""), "{html}");
    assert!(html.contains("<article data-item-id=\"2\""), "{html}");
    assert!(html.contains("<article data-item-id=\"3\""), "{html}");
    assert!(!html.contains("<article data-item-id=\"4\""), "{html}");
    assert_eq!(
        html.matches("class=\"watched-run-loading\"").count(),
        1,
        "{html}"
    );
    assert!(
        html.contains("hx-get=\"/watchlists/1/watched-run?start=4&amp;query=\""),
        "{html}"
    );
    assert!(
        !html.contains("hx-get=\"/watchlists/1/watched-run?start=1"),
        "{html}"
    );
}

#[test]
fn render_watched_run_returns_only_target_run_rows_and_respects_query() {
    let snapshot = detail(
        ItemOrderMode::Release,
        vec![
            item(1, "Alpha One", Some("2020-01-02"), true),
            item(2, "Alpha Two", Some("2020-02-02"), true),
            item(3, "Beta Three", Some("2020-03-02"), false),
            item(4, "Alpha Four", Some("2021-01-02"), true),
        ],
    );
    let first_run = TimelineView::render_watched_run(&snapshot, "alpha", 1, TimelineMode::Index)
        .unwrap()
        .expect("watched run");
    assert!(first_run.contains("data-item-id=\"1\""), "{first_run}");
    assert!(first_run.contains("data-item-id=\"2\""), "{first_run}");
    assert!(!first_run.contains("data-item-id=\"3\""), "{first_run}");
    assert!(first_run.contains("data-item-id=\"4\""), "{first_run}");
    assert!(
        first_run.contains("<div class=\"watched-run-rail\">"),
        "{first_run}"
    );
    assert!(
        first_run.contains("<span class=\"watched-run-subyear\">2020</span>"),
        "{first_run}"
    );
    assert!(
        first_run.contains("<span class=\"watched-run-subyear\">2021</span>"),
        "{first_run}"
    );
    assert!(
        !first_run.contains("<details class=\"watched-run\""),
        "{first_run}"
    );
    assert!(!first_run.contains("class=\"queue-pick\""), "{first_run}");
    assert!(
        first_run.contains("class=\"index-accordion\""),
        "{first_run}"
    );
    let unfiltered_first = TimelineView::render_watched_run(&snapshot, "", 1, TimelineMode::Index)
        .unwrap()
        .expect("unfiltered first watched run");
    assert!(
        unfiltered_first.contains("data-item-id=\"1\""),
        "{unfiltered_first}"
    );
    assert!(
        unfiltered_first.contains("data-item-id=\"2\""),
        "{unfiltered_first}"
    );
    assert!(
        !unfiltered_first.contains("data-item-id=\"4\""),
        "{unfiltered_first}"
    );
    let reel_run = TimelineView::render_watched_run(&snapshot, "alpha", 1, TimelineMode::Reel)
        .unwrap()
        .expect("reel watched run");
    assert!(reel_run.contains("class=\"queue-pick\""), "{reel_run}");
    assert!(
        !reel_run.contains("class=\"index-accordion\""),
        "{reel_run}"
    );
    assert!(
        TimelineView::render_watched_run(&snapshot, "alpha", 3, TimelineMode::Index)
            .unwrap()
            .is_none()
    );
    assert!(
        TimelineView::render_watched_run(&snapshot, "missing", 1, TimelineMode::Index)
            .unwrap()
            .is_none()
    );
}

#[test]
fn filter_matches_title_parent_or_episode_fields() {
    let mut episode = item(2, "Episode", None, false);
    episode.parent_title = Some("A Show".into());
    episode.episode = Some("Pilot".into());
    let snapshot = detail(
        ItemOrderMode::Custom,
        vec![
            item(1, "First", Some("2020-01-02"), true),
            episode,
            item(3, "Last", None, false),
        ],
    );
    for query in ["episode", " SHOW ", "pilot"] {
        let html = fragment(&TimelineView::new(
            &snapshot,
            &TimelineFilters::new(query, false),
        ));
        assert!(html.contains("data-item-id=\"2\""), "{query} {html}");
        assert!(!html.contains("data-item-id=\"1\""), "{query} {html}");
        assert!(!html.contains("data-item-id=\"3\""), "{query} {html}");
    }
}

#[test]
fn showing_watched_items_does_not_collapse_watched_runs() {
    let html = fragment(&view(
        ItemOrderMode::Custom,
        vec![
            item(1, "First", Some("2020-01-02"), true),
            item(2, "Second", None, false),
        ],
        &TimelineFilters::new("", false),
    ));
    assert!(!html.contains("class=\"watched-run\""), "{html}");
    assert!(html.contains("data-item-id=\"1\""), "{html}");
}

#[test]
fn empty_filter_status_appears_on_page_and_fragment() {
    let timeline = view(
        ItemOrderMode::Custom,
        vec![item(1, "First", Some("2020-01-02"), false)],
        &TimelineFilters::new("missing", true),
    );
    for html in [fragment(&timeline), timeline.render_page().unwrap()] {
        assert!(html.contains("No items match these filters."), "{html}");
        assert!(!html.contains("data-item-id="), "{html}");
    }
}

#[test]
fn provider_poster_path_renders_tmdb_cdn_url() {
    let mut first = item(1, "First", Some("2020-01-02"), false);
    first.poster_path = Some("/poster.jpg".into());
    let html = fragment(&view(
        ItemOrderMode::Custom,
        vec![first],
        &TimelineFilters::default(),
    ));
    assert!(
        html.contains("src=\"https://image.tmdb.org/t/p/w200/poster.jpg\""),
        "{html}"
    );
}

#[test]
fn https_poster_path_renders_unchanged() {
    let mut second = item(2, "Second", None, false);
    second.poster_path = Some("https://images.example/poster.jpg".into());
    let html = fragment(&view(
        ItemOrderMode::Custom,
        vec![second],
        &TimelineFilters::default(),
    ));
    assert!(
        html.contains("src=\"https://images.example/poster.jpg\""),
        "{html}"
    );
}

#[test]
fn missing_poster_renders_placeholder() {
    let html = fragment(&view(
        ItemOrderMode::Custom,
        vec![item(3, "Third", None, false)],
        &TimelineFilters::default(),
    ));
    assert!(html.contains("<div class=\"poster placeholder\""), "{html}");
}

#[test]
fn timeline_items_share_one_detail_dialog_and_split_index_and_reel_markup() {
    let movie = item(2, "Second", None, false);
    let mut book = item(3, "Third", None, false);
    book.media_type = MediaType::Book;
    book.poster_path = Some("https://images.example/book.jpg".into());
    let items = vec![movie, book];
    let index_page = view(
        ItemOrderMode::Custom,
        items.clone(),
        &TimelineFilters::default(),
    )
    .render_page()
    .unwrap();
    assert!(index_page.contains("data-view=\"index\""), "{index_page}");
    assert_eq!(index_page.matches("class=\"poster-slot\"").count(), 1);
    assert_eq!(index_page.matches("class=\"timeline-art ").count(), 0);
    assert_eq!(index_page.matches("class=\"queue-pick\"").count(), 0);
    assert_eq!(index_page.matches("class=\"index-details\"").count(), 0);
    assert_eq!(index_page.matches("class=\"index-accordion\"").count(), 2);
    assert_eq!(index_page.matches("id=\"reel-detail\"").count(), 1);
    assert!(
        index_page.contains("hx-get=\"/watchlists/1/items/2/details\""),
        "{index_page}"
    );

    let mut reel_filters = TimelineFilters {
        mode: TimelineMode::Reel,
        ..TimelineFilters::default()
    };
    let reel_page = view(ItemOrderMode::Custom, items.clone(), &reel_filters)
        .render_page()
        .unwrap();
    assert!(reel_page.contains("data-view=\"reel\""), "{reel_page}");
    assert!(reel_page.contains(">Movie</span>"), "{reel_page}");
    assert!(reel_page.contains("data-media=\"book\""), "{reel_page}");
    assert_eq!(reel_page.matches("class=\"poster-slot\"").count(), 1);
    assert_eq!(reel_page.matches("class=\"timeline-art ").count(), 2);
    assert_eq!(reel_page.matches("class=\"queue-pick\"").count(), 2);
    assert_eq!(reel_page.matches("class=\"index-accordion\"").count(), 0);
    assert_eq!(reel_page.matches("class=\"index-details\"").count(), 0);
    assert_eq!(reel_page.matches("id=\"reel-detail\"").count(), 1);
    assert!(reel_page.contains("loading=\"lazy\""), "{reel_page}");
    assert!(
        reel_page.contains("src=\"https://images.example/book.jpg\""),
        "{reel_page}"
    );
    reel_filters.focus = Some(3);
    let html = fragment(&view(ItemOrderMode::Custom, items, &reel_filters));
    assert!(html.contains(">Book</span>"), "{html}");
    assert!(html.contains("data-media=\"movie\""), "{html}");
}

#[test]
fn runtimes_render_in_item_meta() {
    let mut movie = item(2, "Second", None, false);
    movie.runtime = Some(126);
    let mut book = item(3, "Third", None, false);
    book.media_type = MediaType::Book;
    book.runtime = Some(45);
    let mut exact_hour = item(4, "Fourth", None, false);
    exact_hour.runtime = Some(60);
    let mut marathon = item(5, "Fifth", None, false);
    marathon.runtime = Some(77_040);
    let html = fragment(&view(
        ItemOrderMode::Custom,
        vec![movie, book, exact_hour, marathon],
        &TimelineFilters::default(),
    ));
    assert!(
        html.contains("<span class=\"item-meta-runtime\">2h 6m</span>"),
        "{html}"
    );
    assert!(
        html.contains("<span class=\"item-meta-runtime\">45m</span>"),
        "{html}"
    );
    assert!(
        html.contains("<span class=\"item-meta-runtime\">1h</span>"),
        "{html}"
    );
    assert!(
        html.contains("<span class=\"item-meta-runtime\">1,284h</span>"),
        "{html}"
    );
}

#[test]
fn many_book_authors_collapse_with_full_title_tooltip() {
    let mut book = item(2, "Anthology", None, false);
    book.media_type = MediaType::Book;
    book.authors = Some(
        vec![
            "Author One".into(),
            "Author Two".into(),
            "Author Three".into(),
            "Author Four".into(),
            "Author Five".into(),
        ]
        .into(),
    );
    let html = fragment(&view(
        ItemOrderMode::Custom,
        vec![book],
        &TimelineFilters::default(),
    ));
    assert!(
        html.contains("Author One, Author Two, Author Three +2 more"),
        "{html}"
    );
    assert!(
        html.contains("title=\"Author One, Author Two, Author Three, Author Four, Author Five\""),
        "{html}"
    );
}

#[test]
fn long_watchlist_description_renders_expandable_disclosure() {
    let mut snapshot = detail(
        ItemOrderMode::Release,
        vec![item(1, "First", Some("2025-01-01"), false)],
    );
    snapshot.watchlist.watchlist.description = Some("A ".repeat(150));
    let page = TimelineView::new(&snapshot, &TimelineFilters::default())
        .render_page()
        .unwrap();
    assert!(page.contains("watchlist-description-disclosure"), "{page}");
    assert!(page.contains("Show more"), "{page}");
}

#[test]
fn episode_row_renders_parent_sequence_and_release_date() {
    let mut first = item(1, "First", Some("2020-01-02"), false);
    first.parent_title = Some("Parent".into());
    first.media_type = MediaType::Episode;
    first.season = Some(1);
    first.episode = Some("2".into());
    let index_html = fragment(&view(
        ItemOrderMode::Custom,
        vec![first.clone()],
        &TimelineFilters::default(),
    ));
    assert!(
        index_html.contains("<p class=\"item-parent\">Parent</p>"),
        "{index_html}"
    );
    assert!(index_html.contains("<span>S1 E2</span>"), "{index_html}");
    assert!(!index_html.contains("class=\"reel-label\""), "{index_html}");
    assert!(
        index_html.contains("<span>January 2, 2020</span>"),
        "{index_html}"
    );
    let reel_html = fragment(&view(
        ItemOrderMode::Custom,
        vec![first],
        &TimelineFilters {
            mode: TimelineMode::Reel,
            ..TimelineFilters::default()
        },
    ));
    assert!(reel_html.contains(r#"<span class="reel-label">S1 E2</span>"#));
}

#[test]
fn detail_page_includes_progress_filter_and_reorder_endpoint() {
    let page = view(
        ItemOrderMode::Custom,
        vec![item(1, "First", Some("2020-01-02"), false)],
        &TimelineFilters::new("First", true),
    )
    .render_page()
    .unwrap();
    assert!(page.contains("<!doctype html>"), "{page}");
    assert!(page.contains("<title>Watchlist · Janus</title>"), "{page}");
    assert!(page.contains("0/1 Watched"), "{page}");
    assert!(page.contains("0% Complete"), "{page}");
    assert!(page.contains("value=\"First\""), "{page}");
    assert!(
        page.contains("hx-post=\"/watchlists/1/reorder?query=First&amp;unwatched=true\""),
        "{page}"
    );
}

#[test]
fn detail_page_embeds_the_timeline_fragment() {
    let timeline = view(
        ItemOrderMode::Custom,
        vec![item(1, "First", Some("2020-01-02"), false)],
        &TimelineFilters::new("First", true),
    );
    let page = timeline.render_page().unwrap();
    let markup = timeline.render_fragment("").unwrap();
    assert!(page.contains(&markup), "{page}");
}

#[test]
fn reel_prefixes_numeric_custom_episodes() {
    let mut episode = item(1, "Víctor no se da por vencido", None, false);
    episode.source = "custom".into();
    episode.media_type = MediaType::Episode;
    episode.episode = Some("23".into());
    let html = fragment(&view(
        ItemOrderMode::Custom,
        vec![episode],
        &TimelineFilters {
            mode: TimelineMode::Reel,
            ..TimelineFilters::default()
        },
    ));
    assert!(html.contains(r#"<span class="reel-label">Ep. 23</span>"#));
}

fn assert_detail_pair(html: &str, label: &str, value: &str, wide: bool) {
    let class = if wide {
        "index-detail is-wide"
    } else {
        "index-detail"
    };
    let compact: String = html
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("");
    let expected =
        format!(r#"<div class="{class}"><dt>{label}</dt><dd dir="auto">{value}</dd></div>"#);
    assert!(compact.contains(&expected), "missing {expected} in {html}");
}

#[test]
fn movie_accordion_renders_lazy_trigger_and_details_panel() {
    let mut movie = item(1, "Arrival", Some("2016-11-11"), false);
    movie.runtime = Some(116);
    movie.vote_average = Some(7.64);
    movie.source = "tmdb".into();
    movie.added_at = "2024-03-05 14:22:00".into();
    let row_html = fragment(&view(
        ItemOrderMode::Release,
        vec![movie.clone()],
        &TimelineFilters::default(),
    ));
    assert!(row_html.contains("class=\"index-accordion\""), "{row_html}");
    assert!(
        row_html.contains("hx-get=\"/watchlists/1/items/1/details\""),
        "{row_html}"
    );
    assert!(
        row_html.contains(
            "hx-trigger=\"toggle[this.open && !!this.querySelector('.index-details-loading')]\""
        ),
        "{row_html}"
    );
    assert!(
        row_html.contains(r#"<summary class="index-pick">"#),
        "{row_html}"
    );
    assert!(!row_html.contains("class=\"index-details\""), "{row_html}");
    assert!(!row_html.contains("class=\"queue-pick\""), "{row_html}");

    let html = TimelineView::render_item_details(&movie).unwrap();
    assert_detail_pair(&html, "Type", "Movie", false);
    assert_detail_pair(&html, "Released", "November 11, 2016", false);
    assert_detail_pair(&html, "Runtime", "1h 56m", false);
    assert_detail_pair(&html, "Rating", "7.6 / 10", false);
    assert_detail_pair(&html, "Source", "TMDB", false);
    assert_detail_pair(&html, "Added", "March 5, 2024", false);
}

#[test]
fn episode_accordion_renders_series_spelled_sequence_aired_runtime_and_rating() {
    let mut episode = item(2, "Ozymandias", Some("2013-09-15"), false);
    episode.media_type = MediaType::Episode;
    episode.parent_title = Some("Breaking Bad".into());
    episode.season = Some(5);
    episode.episode = Some("14".into());
    episode.runtime = Some(47);
    episode.vote_average = Some(9.9);
    let html = TimelineView::render_item_details(&episode).unwrap();
    assert_detail_pair(&html, "Series", "Breaking Bad", true);
    assert_detail_pair(&html, "Type", "Episode", false);
    assert_detail_pair(&html, "Episode", "Season 5, Episode 14", false);
    assert_detail_pair(&html, "Aired", "September 15, 2013", false);
    assert_detail_pair(&html, "Runtime", "47m", false);
    assert_detail_pair(&html, "Rating", "9.9 / 10", false);
}

#[test]
fn book_accordion_renders_untruncated_authors_published_rating_and_google_books_source() {
    let mut book = item(3, "Anthology", Some("2021-06-08"), false);
    book.media_type = MediaType::Book;
    book.source = "google_books".into();
    book.vote_average = Some(8.4);
    book.authors = Some(
        vec![
            "Author One".into(),
            "Author Two".into(),
            "Author Three".into(),
            "Author Four".into(),
            "Author Five".into(),
        ]
        .into(),
    );
    let html = TimelineView::render_item_details(&book).unwrap();
    assert_detail_pair(
        &html,
        "Authors",
        "Author One, Author Two, Author Three, Author Four, Author Five",
        true,
    );
    assert_detail_pair(&html, "Published", "June 8, 2021", false);
    assert_detail_pair(&html, "Rating", "8.4 / 10", false);
    assert_detail_pair(&html, "Source", "Google Books", false);
}

#[test]
fn game_comic_anime_and_manga_accordions_use_media_specific_labels() {
    let mut game = item(4, "Hollow Knight", Some("2017-02-24"), false);
    game.media_type = MediaType::Game;
    game.source = "rawg".into();
    game.vote_average = Some(9.2);

    let mut comic = item(5, "Watchmen #1", Some("1986-09-01"), false);
    comic.media_type = MediaType::Comic;
    comic.source = "comicvine".into();
    comic.parent_title = Some("Watchmen".into());
    comic.episode = Some("1".into());

    let mut anime = item(6, "Special", None, false);
    anime.media_type = MediaType::Anime;
    anime.source = "anilist".into();
    anime.episode = Some("12".into());

    let mut manga = item(7, "Romance Dawn", Some("1997-07-22"), false);
    manga.media_type = MediaType::Manga;
    manga.source = "jikan".into();
    manga.parent_title = Some("One Piece".into());
    manga.episode = Some("1".into());

    let html = [game, comic, anime, manga]
        .iter()
        .map(|entry| TimelineView::render_item_details(entry).unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    assert_detail_pair(&html, "Type", "Game", false);
    assert_detail_pair(&html, "Released", "February 24, 2017", false);
    assert_detail_pair(&html, "Source", "RAWG", false);
    assert_detail_pair(&html, "Volume", "Watchmen", true);
    assert_detail_pair(&html, "Issue", "#1", false);
    assert_detail_pair(&html, "Published", "September 1, 1986", false);
    assert_detail_pair(&html, "Source", "ComicVine", false);
    assert_detail_pair(&html, "Episode", "Episode 12", false);
    assert_detail_pair(&html, "Source", "AniList", false);
    assert_detail_pair(&html, "Chapter", "1", false);
    assert_detail_pair(&html, "Source", "MyAnimeList", false);
}

#[test]
fn accordion_omits_absent_and_invalid_optional_fields() {
    let mut sparse = item(8, "Untitled", None, false);
    sparse.source = " ".into();
    sparse.vote_average = Some(0.0);
    sparse.runtime = Some(0);
    sparse.added_at = "1970-01-01 00:00:00".into();
    let html = TimelineView::render_item_details(&sparse).unwrap();
    assert_detail_pair(&html, "Type", "Movie", false);
    for omitted in [
        "<dt>Series</dt>",
        "<dt>Episode</dt>",
        "<dt>Author</dt>",
        "<dt>Authors</dt>",
        "<dt>Released</dt>",
        "<dt>Runtime</dt>",
        "<dt>Rating</dt>",
        "<dt>Source</dt>",
        "<dt>Added</dt>",
    ] {
        assert!(!html.contains(omitted), "unexpected {omitted} in {html}");
    }
}

#[test]
fn release_order_defers_only_below_the_fold_year_groups_and_not_nested_rows() {
    let mut items = Vec::new();
    for id in 1..=20 {
        items.push(item(id, &format!("Early {id}"), Some("2020-01-01"), false));
    }
    for id in 21..=25 {
        items.push(item(id, &format!("Later {id}"), Some("2021-01-01"), false));
    }
    let html = fragment(&view(
        ItemOrderMode::Release,
        items,
        &TimelineFilters::new("", false),
    ));
    let first_group = html
        .find("<div class=\"timeline-year-group\">")
        .expect("above-the-fold year group should not be deferred");
    let second_group_tag =
        "<div class=\"timeline-year-group is-deferred\" style=\"--group-rows: 6\">";
    let second_group = html
        .find(second_group_tag)
        .expect("below-the-fold year group should be deferred with relative row count");
    assert!(first_group < second_group, "{html}");
    let later_section = &html[second_group + second_group_tag.len()..];
    assert!(
        !later_section.contains("is-deferred"),
        "rows inside a deferred year group should not duplicate is-deferred: {later_section}"
    );
}

#[test]
fn timeline_markup_emits_explicit_state_classes_without_relying_on_has() {
    let mut poster_movie = item(1, "Poster Movie", Some("2020-01-01"), false);
    poster_movie.poster_path = Some("/poster.jpg".into());
    let mut episode = item(2, "Pilot", Some("2020-01-02"), false);
    episode.media_type = MediaType::Episode;
    episode.parent_title = Some("Shared Show".into());
    episode.season = Some(1);
    episode.episode = Some("1".into());
    let mut second_episode = item(3, "Second", Some("2020-01-09"), false);
    second_episode.media_type = MediaType::Episode;
    second_episode.parent_title = Some("Shared Show".into());
    second_episode.season = Some(1);
    second_episode.episode = Some("2".into());

    let reel_filters = TimelineFilters {
        mode: TimelineMode::Reel,
        ..TimelineFilters::default()
    };
    let custom_reel = fragment(&view(
        ItemOrderMode::Custom,
        vec![poster_movie],
        &reel_filters,
    ));
    assert!(custom_reel.contains("<watchlist-reorder"), "{custom_reel}");
    assert!(
        custom_reel.contains("class=\"is-up-next has-poster\""),
        "{custom_reel}"
    );
    assert!(
        custom_reel.contains("class=\"item-content is-up-next\""),
        "{custom_reel}"
    );

    let shared_reel = fragment(&view(
        ItemOrderMode::Release,
        vec![episode, second_episode],
        &reel_filters,
    ));
    assert!(
        shared_reel.contains("data-view=\"reel\" data-shared-parent"),
        "{shared_reel}"
    );
    assert!(
        shared_reel.contains("class=\"item-content is-up-next has-reel-label\""),
        "{shared_reel}"
    );
    assert!(
        shared_reel.contains("class=\"item-content has-reel-label\""),
        "{shared_reel}"
    );
}
