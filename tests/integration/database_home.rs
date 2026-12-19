use crate::common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{Fixture, body, change_v1};
use janus_v2::{
    LineupReference, SkipOutcome, SystemLineupKey, Watchlists,
    browse::{BrowseFilters, BrowseView},
    read_lineup,
};
use sea_orm::ConnectionTrait;
use tower::ServiceExt;

async fn detail_app(fixture: &Fixture) -> axum::Router {
    janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap())
}

#[tokio::test]
async fn existing_watchlist_escapes_titles() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;
    let html = body(
        app.oneshot(
            Request::builder()
                .uri("/watchlists/41")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(html.contains("Café 東京 &#60;collection&#62;"), "{html}");
    assert!(html.contains("Opening &#60;script&#62;"));
    assert!(!html.contains("Opening <script>"));
}

#[tokio::test]
async fn existing_watchlist_renders_one_detail_poster_for_the_selected_item() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;
    for (item_id, poster_url) in [
        (102, "https://image.tmdb.org/t/p/w200/poster.jpg"),
        (103, "https://images.example/poster.jpg"),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/watchlists/41?focus={item_id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let html = body(response).await;
        assert!(html.contains(&format!("src=\"{poster_url}\"")));
        assert_eq!(html.matches("class=\"poster-slot\"").count(), 1);
    }
}

#[tokio::test]
async fn existing_watchlist_renders_timeline_reorder_chrome() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;
    let html = body(
        app.oneshot(
            Request::builder()
                .uri("/watchlists/41")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(html.contains("class=\"timeline\""), "{html}");
    assert!(html.contains("<watchlist-reorder"), "{html}");
    assert!(!html.contains("data-mode=\"custom\""), "{html}");
    assert!(html.contains("id=\"reorder-recovery\""), "{html}");
    assert!(html.contains("closedby=\"any\""), "{html}");
    assert!(html.contains("id=\"watchlist-dialog-help\""), "{html}");
    assert!(
        html.contains("aria-describedby=\"watchlist-dialog-help\""),
        "{html}"
    );
    assert!(
        html.contains("data-watchlist-dialog-open=\"edit\""),
        "{html}"
    );
    assert!(html.contains("hx-post=\"/watchlists/41\""), "{html}");
    assert!(
        html.contains("value=\"Café 東京 &#60;collection&#62;\""),
        "{html}"
    );
    assert!(
        html.contains("hx-post=\"/watchlists/41/reorder?query=&amp;unwatched=true\""),
        "{html}"
    );
}

#[tokio::test]
async fn existing_watchlist_keeps_release_item_order() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;
    let html = body(
        app.oneshot(
            Request::builder()
                .uri("/watchlists/41")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(html.contains("<details class=\"watched-run\""), "{html}");
    assert!(
        !html.contains("<article data-item-id=\"102\""),
        "collapsed watched run should not render articles initially: {html}"
    );
    assert!(
        html.find("data-watched-run-ids=\"102\"").unwrap()
            < html.find("data-item-id=\"101\"").unwrap()
    );
    assert!(
        html.find("data-item-id=\"101\"").unwrap() < html.find("data-item-id=\"103\"").unwrap()
    );
}

#[tokio::test]
async fn existing_watchlist_filters_unwatched_query() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;
    let filtered = body(
        app.oneshot(
            Request::builder()
                .uri("/watchlists/41?query=show&unwatched=true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(filtered.contains("data-item-id=\"101\""));
    assert!(filtered.contains("<details class=\"watched-run\""));
    assert!(!filtered.contains("<article data-item-id=\"102\""));
    assert!(!filtered.contains("data-item-id=\"103\""));
}

#[tokio::test]
async fn watched_run_endpoint_loads_collapsed_run_and_focus_opens_it_eagerly() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;

    let run = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/watched-run?start=102&query=show")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(run.status(), StatusCode::OK);
    let run_html = body(run).await;
    assert!(
        run_html.contains("<article data-item-id=\"102\""),
        "{run_html}"
    );
    assert!(!run_html.contains("data-item-id=\"101\""), "{run_html}");
    assert!(
        !run_html.contains("<details class=\"watched-run\""),
        "{run_html}"
    );

    let missing_run = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/watched-run?start=101")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_run.status(), StatusCode::NOT_FOUND);

    let focused_page = body(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/watchlists/41?focus=102")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(
        focused_page.contains("<article data-item-id=\"102\""),
        "{focused_page}"
    );
    assert!(
        !focused_page.contains("watched-run-loading"),
        "{focused_page}"
    );

    let expanded_page = body(
        app.oneshot(
            Request::builder()
                .uri("/watchlists/41?expand=102")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(
        expanded_page.contains("<article data-item-id=\"102\""),
        "{expanded_page}"
    );
    assert!(
        !expanded_page.contains("watched-run-loading"),
        "{expanded_page}"
    );
}

#[tokio::test]
async fn missing_watchlist_detail_is_not_found() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/watchlists/999")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn watchlist_detail_reads_do_not_write_database_bytes() {
    let fixture = Fixture::v1().await;
    let before = std::fs::read(&fixture.0).unwrap();
    let app = detail_app(&fixture).await;
    let _ = body(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/watchlists/41")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    let _ = app
        .oneshot(
            Request::builder()
                .uri("/watchlists/41?query=show&unwatched=true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(&fixture.0).unwrap(),
        before,
        "reads must preserve database bytes, schema and migration metadata"
    );
}

#[tokio::test]
async fn watchlist_home_renders_v1_cards_and_create_dialog() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/watchlists")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()["vary"],
        "HX-Request, HX-History-Restore-Request, Accept"
    );
    assert_eq!(response.headers()["cache-control"], "no-cache");
    let html = body(response).await;
    assert!(
        html.contains("<h1 class=\"home-title\" data-merge-title>My Lists</h1>"),
        "{html}"
    );
    assert!(html.contains("2 watchlists, 3 items"), "{html}");
    assert!(html.contains("class=\"watchlist-card\""), "{html}");
    assert!(html.contains("href=\"/watchlists/41\""), "{html}");
    assert!(html.contains("Empty (1)"), "{html}");
    assert!(
        html.contains("hx-get=\"/watchlists/sections/empty\""),
        "{html}"
    );
    assert!(html.contains("1 of 3 watched"), "{html}");
    assert!(
        html.contains("Next: E1 • Opening &#60;script&#62;"),
        "{html}"
    );
    assert!(html.contains("role=\"progressbar\""), "{html}");
    assert!(html.contains("aria-label=\"Primary navigation\""), "{html}");
    assert!(!html.contains("Completed (0)"), "{html}");
    assert!(
        html.contains("data-watchlist-dialog-open=\"create\""),
        "{html}"
    );
    assert!(html.contains("id=\"watchlist-dialog\""), "{html}");
    assert!(html.contains("hx-post=\"/watchlists\""), "{html}");
    assert!(html.contains("Create New List"), "{html}");
}

#[tokio::test]
async fn watchlist_home_honors_etag_not_modified() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let etag = response.headers()["etag"].to_str().unwrap().to_string();
    let not_modified = app
        .oneshot(
            Request::builder()
                .uri("/watchlists")
                .header("if-none-match", &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(not_modified.status(), StatusCode::NOT_MODIFIED);
}

#[tokio::test]
async fn watchlist_home_json_search_returns_matching_cards() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;
    let json_response = app
        .oneshot(
            Request::builder()
                .uri("/watchlists?query=caf%C3%A9")
                .header("accept", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(json_response.headers()["content-type"], "application/json");
    let json: serde_json::Value = serde_json::from_str(&body(json_response).await).unwrap();
    assert_eq!(json["query"], "café");
    assert_eq!(json["is_search"], true);
    assert_eq!(json["sections"][0]["cards"][0]["id"], 41);
}

#[tokio::test]
async fn watchlist_detail_shares_primary_navigation() {
    let fixture = Fixture::v1().await;
    let app = detail_app(&fixture).await;
    let detail = body(
        app.oneshot(
            Request::builder()
                .uri("/watchlists/41")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(
        detail.contains("aria-label=\"Primary navigation\""),
        "{detail}"
    );
    assert!(detail.contains("href=\"/watchlists\""), "{detail}");
}

#[tokio::test]
async fn watchlist_home_search_matches_unicode_nfc() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "many");
    let app = detail_app(&fixture).await;
    let response = app
        .oneshot(
            Request::builder()
                .uri("/watchlists?query=CAFE%CC%81")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let html = body(response).await;
    assert!(html.contains("Search results"), "{html}");
    assert!(html.contains("1 of 62 watchlists"), "{html}");
    assert!(html.contains("href=\"/watchlists/41\""), "{html}");
    assert!(!html.contains("href=\"/watchlists/42\""), "{html}");
}

#[tokio::test]
async fn watchlist_home_htmx_search_pages_browse_fragment() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "many");
    let app = detail_app(&fixture).await;
    let fragment = body(
        app.oneshot(
            Request::builder()
                .uri("/watchlists?query=list")
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(fragment.contains("id=\"watchlist-browse\""), "{fragment}");
    assert!(!fragment.contains("<html"), "{fragment}");
    assert!(fragment.contains("Bulk list 00"), "{fragment}");
    assert!(fragment.contains("id=\"browse-more\""), "{fragment}");
    assert!(fragment.contains("Load more watchlists"), "{fragment}");
    assert!(fragment.contains("hx-trigger=\"intersect\""), "{fragment}");
    assert!(!fragment.contains("Next page"), "{fragment}");
}

#[tokio::test]
async fn watchlist_home_history_restore_returns_full_document() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "many");
    let app = detail_app(&fixture).await;
    let restored = body(
        app.oneshot(
            Request::builder()
                .uri("/watchlists?query=list")
                .header("hx-request", "true")
                .header("hx-history-restore-request", "true")
                .header("accept", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(restored.contains("<!doctype html>"), "{restored}");
    assert!(restored.contains("id=\"watchlist-search\""), "{restored}");
    assert!(
        restored.contains("aria-label=\"Primary navigation\""),
        "{restored}"
    );
}

#[tokio::test]
async fn watchlist_home_empty_search_shows_clear_affordance() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "many");
    let app = detail_app(&fixture).await;
    let empty = body(
        app.oneshot(
            Request::builder()
                .uri("/watchlists?query=missing")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(
        empty.contains("No watchlists match your search."),
        "{empty}"
    );
    assert!(empty.contains("Clear search"), "{empty}");
}

#[tokio::test]
async fn watchlist_home_defers_collapsible_sections_and_prioritizes_above_fold_covers() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    database
        .execute_unprepared("UPDATE watchlist_items SET poster_path = '/poster.jpg' WHERE id = 101")
        .await
        .unwrap();
    let app = janus_v2::database_router(database);
    let html = body(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/watchlists")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(
        !html.contains("aria-label=\"Select watchlists to merge\""),
        "Merge lists button must not override its visible text with a mismatched aria-label"
    );
    assert!(html.contains("fetchpriority=\"high\""), "{html}");
    assert!(
        !html.contains("fetchpriority=\"high\" loading=\"lazy\""),
        "LCP priority cover must not combine fetchpriority=high with loading=lazy"
    );
    assert!(
        html.contains("hx-get=\"/watchlists/sections/empty\""),
        "{html}"
    );
    assert!(
        !html.contains("href=\"/watchlists/42\""),
        "Collapsed Empty section cards must not be rendered inline on initial load"
    );

    let empty_section = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/sections/empty")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(empty_section.status(), StatusCode::OK);
    let empty_html = body(empty_section).await;
    assert!(
        empty_html.contains("href=\"/watchlists/42\""),
        "{empty_html}"
    );
    assert!(
        empty_html.contains("class=\"cover-placeholder\""),
        "{empty_html}"
    );

    let missing = app
        .oneshot(
            Request::builder()
                .uri("/watchlists/sections/invalid")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn home_still_lists_a_cooling_watchlist_in_rotation() {
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    assert_eq!(
        lists.skip_watchlist(41).await.unwrap(),
        SkipOutcome::Skipped
    );
    let television = read_lineup(&lists, LineupReference::System(SystemLineupKey::Television))
        .await
        .unwrap()
        .unwrap();
    assert!(
        television
            .eligible_watchlists()
            .iter()
            .all(|summary| summary.watchlist.id != 41)
    );

    let view = BrowseView::build(
        &lists.all_summaries().await.unwrap(),
        &BrowseFilters::default(),
    )
    .unwrap();

    let card = view
        .sections
        .iter()
        .filter(|section| section.title == Some("Watchlists"))
        .flat_map(|section| &section.cards)
        .find(|card| card.id == 41)
        .expect("cooling watchlist stays in the Watchlists section");
    assert!(card.can_skip);
}

#[tokio::test]
async fn watchlist_home_pages_rotation_and_leaves_other_lifecycles_unrendered() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    database
        .execute_unprepared(
            "WITH RECURSIVE seq(n) AS (
                SELECT 0
                UNION ALL
                SELECT n + 1 FROM seq WHERE n < 49
            )
            INSERT INTO watchlists (name, item_order_mode, last_watched_at)
            SELECT printf('Paged %02d', n), 'release', '1000-01-01 00:00:00.000' FROM seq",
        )
        .await
        .unwrap();
    database
        .execute_unprepared(
            "INSERT INTO watchlists (name, item_order_mode, last_watched_at)
             VALUES ('Paged tail', 'release', '9999-01-01 00:00:00.000')",
        )
        .await
        .unwrap();
    database
        .execute_unprepared(
            "INSERT INTO watchlist_items (watchlist_id, tmdb_id, source, media_type, title, is_watched)
             SELECT id, printf('paged-%d', id), 'tmdb', 'movie', name, 0
             FROM watchlists
             WHERE name GLOB 'Paged [0-9][0-9]' OR name = 'Paged tail'",
        )
        .await
        .unwrap();
    let app = janus_v2::database_router(database);

    let html = body(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/watchlists")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(html.matches("data-watchlist-id=\"").count(), 50, "{html}");
    assert!(html.contains("id=\"browse-more\""), "{html}");
    assert!(html.contains("Load more watchlists"), "{html}");
    assert!(!html.contains("Next page"), "{html}");
    assert!(html.contains("Empty (1)"), "{html}");
    assert!(
        html.find("id=\"watchlist-lifecycle-sections\"").unwrap()
            < html.find("id=\"watchlist-grid\"").unwrap(),
        "collapsible lifecycle sections must appear above the infinite grid"
    );
    assert!(html.contains("Paged 00"), "{html}");
    assert!(!html.contains("Paged tail"), "{html}");
    assert!(!html.contains("Paged 49"), "{html}");
    assert!(
        !html.contains("href=\"/watchlists/42\""),
        "empty list stays out of the first paint"
    );

    let json_response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists")
                .header("accept", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(json_response.status(), StatusCode::OK);
    let json: serde_json::Value = serde_json::from_str(&body(json_response).await).unwrap();
    assert_eq!(json["is_search"], false);
    assert_eq!(json["sections"][0]["card_count"], 52);
    assert_eq!(json["sections"][0]["cards"].as_array().unwrap().len(), 50);
    let empty = json["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|section| section["title"] == "Empty")
        .unwrap();
    assert_eq!(empty["card_count"], 1);
    assert!(empty["cards"].as_array().unwrap().is_empty());
    let cursor = json["next_cursor"].as_str().unwrap();

    // Append-only HTMX chunk returns only the next slice and updates #browse-loaded OOB.
    let chunk_response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/watchlists?cursor={cursor}&append=true&loaded=50"))
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(chunk_response.status(), StatusCode::OK);
    let chunk_html = body(chunk_response).await;
    assert!(
        !chunk_html.contains("id=\"watchlist-browse\""),
        "{chunk_html}"
    );
    assert!(!chunk_html.contains("id=\"browse-more\""), "{chunk_html}");
    assert!(chunk_html.contains("Paged 49"), "{chunk_html}");
    assert!(chunk_html.contains("Paged tail"), "{chunk_html}");
    assert!(
        chunk_html.contains("id=\"browse-loaded\"")
            && chunk_html.contains("value=\"52\"")
            && chunk_html.contains("hx-swap-oob=\"outerHTML\""),
        "{chunk_html}"
    );

    // Progressive enhancement: non-HTMX GET on cursor returns the full HTML page.
    let fallback_response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/watchlists?cursor={cursor}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(fallback_response.status(), StatusCode::OK);
    let fallback_html = body(fallback_response).await;
    assert!(fallback_html.contains("<!doctype html>"), "{fallback_html}");
    assert!(fallback_html.contains("Paged 49"), "{fallback_html}");
    assert!(fallback_html.contains("Paged tail"), "{fallback_html}");

    // Watermark refresh returns all loaded cards instead of resetting to 50.
    let refreshed_response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists?loaded=52")
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(refreshed_response.status(), StatusCode::OK);
    let refreshed_html = body(refreshed_response).await;
    assert_eq!(
        refreshed_html.matches("data-watchlist-id=\"").count(),
        52,
        "{refreshed_html}"
    );
    assert!(refreshed_html.contains("Paged tail"), "{refreshed_html}");

    let second_response = app
        .oneshot(
            Request::builder()
                .uri(format!("/watchlists?cursor={cursor}"))
                .header("accept", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(second_response.status(), StatusCode::OK);
    let second: serde_json::Value = serde_json::from_str(&body(second_response).await).unwrap();
    let names = second["sections"][0]["cards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|card| card["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(names, vec!["Paged 49", "Paged tail"]);
    assert!(second["next_cursor"].is_null());
    assert_eq!(second["sections"][0]["card_count"], 52);
}
