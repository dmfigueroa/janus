use janus_v2::{
    ItemOrderMode, MediaType, TimelineFilters, TimelineMode, TimelineView, WatchlistDetail, WatchlistItem,
    WatchlistRecord, WatchlistStats, WatchlistSummary,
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

fn assert_detail_pair(html: &str, label: &str, value: &str, wide: bool) {
    let class = if wide { "index-detail is-wide" } else { "index-detail" };
    let compact: String = html.lines().map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>().join("");
    let expected = format!(r#"<div class="{class}"><dt>{label}</dt><dd dir="auto">{value}</dd></div>"#);
    assert!(compact.contains(&expected), "missing {expected} in {html}");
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
    assert!(html.contains("hx-get=\"/watchlists/1/watched-run?start=1&amp;query=\""), "{html}");
    assert!(
        html.contains("hx-trigger=\"toggle[this.open && !!this.querySelector('.watched-run-loading')]\""),
        "{html}"
    );
    assert!(html.contains("data-watched-run-ids=\"1,2,3\""), "{html}");
}

#[test]
fn release_order_folds_adjacent_watched_years_into_one_span() {
    let items = vec![
        item(1, "A New Hope", Some("1977-05-25"), true),
        item(2, "Empire Strikes Back", Some("1980-05-21"), true),
        item(3, "Return of the Jedi", Some("1983-05-25"), true),
        item(4, "Ambush", Some("2008-10-03"), true),
        item(5, "Rising Malevolence", Some("2008-10-03"), false),
    ];
    let collapsed = fragment(&view(ItemOrderMode::Release, items.clone(), &TimelineFilters::default()));
    assert_eq!(collapsed.matches("class=\"watched-run is-span\"").count(), 1, "{collapsed}");
    assert!(collapsed.contains("data-watched-run-ids=\"1,2,3,4\""), "{collapsed}");
    assert!(collapsed.contains("<span class=\"watched-run-range\">1977–2008</span>"), "{collapsed}");
    assert!(collapsed.contains("4 watched") && collapsed.contains("· 4 years"), "{collapsed}");
    assert!(collapsed.contains("A New Hope → Ambush"), "{collapsed}");
    assert!(!collapsed.contains("<h2>1977</h2>") && collapsed.contains("<h2>2008</h2>"), "{collapsed}");
    assert_eq!(collapsed.matches("<article").count(), 1, "{collapsed}");

    let expanded = fragment(&view(
        ItemOrderMode::Release,
        items,
        &TimelineFilters { focus: Some(2), ..TimelineFilters::default() },
    ));
    assert!(expanded.contains("<div class=\"watched-run-rail\">"), "{expanded}");
    assert!(expanded.contains("<span class=\"watched-run-subyear\">1977</span>"), "{expanded}");
    assert!(expanded.contains("<span class=\"watched-run-subyear-hint\">unwatched below</span>"), "{expanded}");
    assert!(expanded.contains("data-watched-run-collapse") && expanded.contains("Collapse 1977–2008"), "{expanded}");

    let interior = fragment(&view(
        ItemOrderMode::Release,
        vec![
            item(1, "First", Some("2020-01-02"), false),
            item(2, "Middle", Some("2020-02-02"), true),
            item(3, "Last", Some("2020-03-02"), false),
        ],
        &TimelineFilters::default(),
    ));
    assert_eq!(interior.matches("<h2>2020</h2>").count(), 1, "{interior}");
    assert_eq!(interior.matches("class=\"watched-run\"").count(), 1, "{interior}");
}

#[test]
fn focused_watched_item_opens_only_its_watched_run_eagerly() {
    let filters = TimelineFilters { focus: Some(2), ..TimelineFilters::default() };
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
    assert_eq!(html.matches("class=\"watched-run-loading\"").count(), 1, "{html}");
    assert!(html.contains("hx-get=\"/watchlists/1/watched-run?start=4&amp;query=\""), "{html}");
    assert!(!html.contains("hx-get=\"/watchlists/1/watched-run?start=1"), "{html}");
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
    let first_run =
        TimelineView::render_watched_run(&snapshot, "alpha", 1, TimelineMode::Index).unwrap().expect("watched run");
    assert!(first_run.contains("data-item-id=\"1\"") && first_run.contains("data-item-id=\"2\""));
    assert!(!first_run.contains("data-item-id=\"3\"") && first_run.contains("data-item-id=\"4\""));
    assert!(first_run.contains("<div class=\"watched-run-rail\">"));
    assert!(first_run.contains("<span class=\"watched-run-subyear\">2020</span>"));
    assert!(first_run.contains("<span class=\"watched-run-subyear\">2021</span>"));
    assert!(!first_run.contains("<details class=\"watched-run\""));
    assert!(first_run.contains("class=\"index-accordion\"") && !first_run.contains("class=\"queue-pick\""));

    let unfiltered_first = TimelineView::render_watched_run(&snapshot, "", 1, TimelineMode::Index)
        .unwrap()
        .expect("unfiltered first watched run");
    assert!(unfiltered_first.contains("data-item-id=\"1\"") && !unfiltered_first.contains("data-item-id=\"4\""));

    let reel_run =
        TimelineView::render_watched_run(&snapshot, "alpha", 1, TimelineMode::Reel).unwrap().expect("reel watched run");
    assert!(reel_run.contains("class=\"queue-pick\"") && !reel_run.contains("class=\"index-accordion\""));
    assert!(TimelineView::render_watched_run(&snapshot, "alpha", 3, TimelineMode::Index).unwrap().is_none());
    assert!(TimelineView::render_watched_run(&snapshot, "missing", 1, TimelineMode::Index).unwrap().is_none());
}

#[test]
fn filter_matches_title_parent_or_episode_fields() {
    let mut episode = item(2, "Episode", None, false);
    episode.parent_title = Some("A Show".into());
    episode.episode = Some("Pilot".into());
    let snapshot = detail(
        ItemOrderMode::Custom,
        vec![item(1, "First", Some("2020-01-02"), true), episode, item(3, "Last", None, false)],
    );
    for query in ["episode", " SHOW ", "pilot"] {
        let html = fragment(&TimelineView::new(&snapshot, &TimelineFilters::new(query, false)));
        assert!(html.contains("data-item-id=\"2\""), "{query} {html}");
        assert!(!html.contains("data-item-id=\"1\""), "{query} {html}");
        assert!(!html.contains("data-item-id=\"3\""), "{query} {html}");
    }
}

#[test]
fn timeline_items_share_one_detail_dialog_and_split_index_and_reel_markup() {
    let mut movie = item(2, "Second", None, false);
    movie.poster_path = Some("/poster.jpg".into());
    let mut book = item(3, "Third", None, false);
    book.media_type = MediaType::Book;
    book.poster_path = Some("https://images.example/book.jpg".into());
    let items = vec![movie.clone(), book];
    let index_page = view(ItemOrderMode::Custom, items.clone(), &TimelineFilters::default()).render_page().unwrap();
    assert!(index_page.contains("data-view=\"index\""));
    assert_eq!(index_page.matches("class=\"poster-slot\"").count(), 1);
    assert_eq!(index_page.matches("class=\"timeline-art ").count(), 1);
    assert_eq!(index_page.matches("class=\"queue-pick\"").count(), 0);
    assert_eq!(index_page.matches("class=\"index-details\"").count(), 1);
    assert_eq!(index_page.matches("class=\"index-accordion\"").count(), 2);
    assert_eq!(index_page.matches("id=\"reel-detail\"").count(), 1);
    assert!(index_page.contains("data-cover-row"));
    assert!(index_page.contains("hx-get=\"/watchlists/1/items/3/details\""));

    let mut reel_filters = TimelineFilters { mode: TimelineMode::Reel, ..TimelineFilters::default() };
    let reel_page = view(ItemOrderMode::Custom, items.clone(), &reel_filters).render_page().unwrap();
    assert!(reel_page.contains("data-view=\"reel\""));
    assert!(reel_page.contains(">Movie</span>") && reel_page.contains("data-media=\"book\""));
    assert_eq!(reel_page.matches("class=\"queue-pick\"").count(), 2);
    assert_eq!(reel_page.matches("class=\"index-accordion\"").count(), 0);
    assert!(reel_page.contains("loading=\"lazy\"") && reel_page.contains("src=\"https://images.example/book.jpg\""));
    assert!(reel_page.contains("class=\"is-up-next has-poster\""));
    assert!(reel_page.contains("class=\"item-content is-up-next\""));
    reel_filters.focus = Some(3);
    let focused_reel = fragment(&view(ItemOrderMode::Custom, items, &reel_filters));
    assert!(focused_reel.contains(">Book</span>") && focused_reel.contains("data-media=\"movie\""));

    let mut ep_one = item(10, "Pilot", Some("2020-01-02"), false);
    ep_one.media_type = MediaType::Episode;
    ep_one.parent_title = Some("Shared Show".into());
    ep_one.season = Some(1);
    ep_one.episode = Some("1".into());
    let mut ep_two = ep_one.clone();
    ep_two.id = 11;
    ep_two.episode = Some("2".into());
    let shared_reel = fragment(&view(ItemOrderMode::Release, vec![ep_one, ep_two], &reel_filters));
    assert!(shared_reel.contains("data-view=\"reel\" data-shared-parent"));
    assert!(shared_reel.contains("class=\"item-content is-up-next has-reel-label\""));
    assert!(shared_reel.contains("class=\"item-content has-reel-label\""));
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
    let html = fragment(&view(ItemOrderMode::Custom, vec![book], &TimelineFilters::default()));
    assert!(html.contains("Author One, Author Two, Author Three +2 more"), "{html}");
    assert!(html.contains("title=\"Author One, Author Two, Author Three, Author Four, Author Five\""), "{html}");
}

#[test]
fn episode_row_renders_parent_sequence_and_release_date() {
    let mut first = item(1, "First", Some("2020-01-02"), false);
    first.parent_title = Some("Parent".into());
    first.media_type = MediaType::Episode;
    first.season = Some(1);
    first.episode = Some("2".into());
    let index_html = fragment(&view(ItemOrderMode::Custom, vec![first.clone()], &TimelineFilters::default()));
    assert!(index_html.contains("<p class=\"item-parent\">Parent</p>"), "{index_html}");
    assert!(index_html.contains("<span>S1 E2</span>"), "{index_html}");
    assert!(!index_html.contains("class=\"reel-label\""), "{index_html}");
    assert!(index_html.contains(r#"<span class="item-meta-date">January 2, 2020</span>"#), "{index_html}");
    let reel_html = fragment(&view(
        ItemOrderMode::Custom,
        vec![first],
        &TimelineFilters { mode: TimelineMode::Reel, ..TimelineFilters::default() },
    ));
    assert!(reel_html.contains(r#"<span class="reel-label">S1 E2</span>"#));
}

#[test]
fn media_accordions_render_media_specific_details_and_lazy_triggers() {
    let mut movie = item(1, "Arrival", Some("2016-11-11"), false);
    movie.runtime = Some(116);
    movie.vote_average = Some(7.64);
    movie.source = "tmdb".into();
    movie.added_at = "2024-03-05 14:22:00".into();
    let second = item(2, "Interstellar", Some("2014-11-07"), false);
    let row_html = fragment(&view(ItemOrderMode::Release, vec![second, movie.clone()], &TimelineFilters::default()));
    assert!(row_html.contains("hx-get=\"/watchlists/1/items/1/details\""));
    assert!(row_html.contains("hx-trigger=\"toggle[this.open && !!this.querySelector('.index-details-loading')]\""));
    assert_eq!(row_html.matches("class=\"index-details\"").count(), 1);

    let movie_html = TimelineView::render_item_details(&movie).unwrap();
    assert_detail_pair(&movie_html, "Type", "Movie", false);
    assert_detail_pair(&movie_html, "Released", "November 11, 2016", false);
    assert_detail_pair(&movie_html, "Runtime", "1h 56m", false);
    assert_detail_pair(&movie_html, "Rating", "7.6 / 10", false);
    assert_detail_pair(&movie_html, "Source", "TMDB", false);
    assert_detail_pair(&movie_html, "Added", "March 5, 2024", false);

    let mut episode = item(2, "Ozymandias", Some("2013-09-15"), false);
    episode.media_type = MediaType::Episode;
    episode.parent_title = Some("Breaking Bad".into());
    episode.season = Some(5);
    episode.episode = Some("14".into());
    episode.runtime = Some(47);
    episode.vote_average = Some(9.9);
    let episode_html = TimelineView::render_item_details(&episode).unwrap();
    assert_detail_pair(&episode_html, "Series", "Breaking Bad", true);
    assert_detail_pair(&episode_html, "Episode", "Season 5, Episode 14", false);
    assert_detail_pair(&episode_html, "Aired", "September 15, 2013", false);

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
    let book_html = TimelineView::render_item_details(&book).unwrap();
    assert_detail_pair(&book_html, "Authors", "Author One, Author Two, Author Three, Author Four, Author Five", true);
    assert_detail_pair(&book_html, "Published", "June 8, 2021", false);
    assert_detail_pair(&book_html, "Source", "Google Books", false);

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
    let combined = [game, comic, anime, manga]
        .iter()
        .map(|entry| TimelineView::render_item_details(entry).unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    assert_detail_pair(&combined, "Source", "RAWG", false);
    assert_detail_pair(&combined, "Volume", "Watchmen", true);
    assert_detail_pair(&combined, "Issue", "#1", false);
    assert_detail_pair(&combined, "Episode", "Episode 12", false);
    assert_detail_pair(&combined, "Source", "AniList", false);
    assert_detail_pair(&combined, "Chapter", "1", false);
    assert_detail_pair(&combined, "Source", "MyAnimeList", false);

    let mut sparse = item(8, "Untitled", None, false);
    sparse.source = " ".into();
    sparse.vote_average = Some(0.0);
    sparse.runtime = Some(0);
    sparse.added_at = "1970-01-01 00:00:00".into();
    let sparse_html = TimelineView::render_item_details(&sparse).unwrap();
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
        assert!(!sparse_html.contains(omitted), "unexpected {omitted}");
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
    let html = fragment(&view(ItemOrderMode::Release, items, &TimelineFilters::new("", false)));
    let first_group =
        html.find("<div class=\"timeline-year-group\">").expect("above-the-fold year group should not be deferred");
    let second_group_tag = "<div class=\"timeline-year-group is-deferred\" style=\"--group-rows: 6\">";
    let second_group =
        html.find(second_group_tag).expect("below-the-fold year group should be deferred with relative row count");
    assert!(first_group < second_group, "{html}");
    let later_section = &html[second_group + second_group_tag.len()..];
    assert!(
        !later_section.contains("is-deferred"),
        "rows inside a deferred year group should not duplicate is-deferred: {later_section}"
    );
}
