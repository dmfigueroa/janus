use crate::common;

use axum::{body::Body, http::Request};
use common::{body, seeded_memory_db};
use tower::ServiceExt;

#[tokio::test]
async fn focus_selection_returns_only_card_and_changed_selection_buttons() {
    let app = janus_v2::database_router(seeded_memory_db().await);
    let response = app
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/focus/103?focus=101")
                .header("HX-Request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let html = body(response).await;
    assert!(html.contains("id=\"queue-focus\""));
    assert!(html.contains("id=\"timeline-focus\" name=\"focus\" value=\"103\""));
    assert!(html.contains("id=\"focus-item-101\""));
    assert!(html.contains("id=\"focus-item-103\""));
    assert_eq!(html.matches("class=\"queue-pick\"").count(), 2);
    assert_eq!(html.matches("hx-swap-oob=\"outerHTML\"").count(), 2);
    assert!(!html.contains("class=\"timeline\""));
    assert!(!html.contains("<article"));
    assert!(!html.contains("<html"));
}

#[tokio::test]
async fn selecting_same_focus_returns_one_button_and_missing_watchlist_returns_not_found() {
    let app = janus_v2::database_router(seeded_memory_db().await);
    let response = app
        .clone()
        .oneshot(Request::builder().uri("/watchlists/41/focus/103?focus=103&query=Last").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let html = body(response).await;
    assert_eq!(html.matches("class=\"queue-pick\"").count(), 1);
    assert!(html.contains("aria-pressed=\"true\""));
    let missing =
        app.oneshot(Request::builder().uri("/watchlists/9999/focus/103").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(missing.status(), 404);
}

#[tokio::test]
async fn watched_and_reorder_forms_keep_the_focus_included_in_the_request_body() {
    let app = janus_v2::database_router(seeded_memory_db().await);
    let watched = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/102/watched")
                .header("HX-Request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("isWatched=false&focus=103"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(watched.status(), 200);
    assert!(body(watched).await.contains("<h3 dir=\"auto\">Last</h3>"));
    let reordered = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
                .header("HX-Request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("movedItemId=101&referenceItemId=103&position=before&focus=103"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reordered.status(), 200);
    assert!(body(reordered).await.contains("<h3 dir=\"auto\">Last</h3>"));
}

#[tokio::test]
async fn automatic_focus_is_deselected_without_pinning_the_default_for_later_writes() {
    let app = janus_v2::database_router(seeded_memory_db().await);
    let page =
        app.clone().oneshot(Request::builder().uri("/watchlists/41").body(Body::empty()).unwrap()).await.unwrap();
    assert!(body(page).await.contains("name=\"focus\" value=\"101\" disabled"));
    let selected =
        app.oneshot(Request::builder().uri("/watchlists/41/focus/103").body(Body::empty()).unwrap()).await.unwrap();
    let html = body(selected).await;
    assert!(html.contains("id=\"focus-item-101\""));
    assert!(html.contains("id=\"focus-item-103\""));
    assert_eq!(html.matches("aria-pressed=\"true\"").count(), 1);
}

#[tokio::test]
async fn view_cookie_and_htmx_switch_split_index_and_reel_markup() {
    let app = janus_v2::database_router(seeded_memory_db().await);

    let index_response =
        app.clone().oneshot(Request::builder().uri("/watchlists/41").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(index_response.status(), 200);
    assert_eq!(index_response.headers()["vary"], "Cookie, Referer");
    let index_html = body(index_response).await;
    assert!(index_html.contains("data-view=\"index\""), "{index_html}");
    assert!(!index_html.contains("class=\"queue-pick\""), "{index_html}");
    assert!(index_html.contains("data-cover-row"), "{index_html}");
    assert!(index_html.contains(r#"<details class="index-accordion">"#), "{index_html}");
    assert!(!index_html.contains(r#"class="index-accordion" open"#), "{index_html}");
    assert!(index_html.contains("class=\"index-details\""), "{index_html}");
    assert!(!index_html.contains("hx-get=\"/watchlists/41/items/101/details\""), "{index_html}");
    assert!(index_html.contains("hx-get=\"/watchlists/41/items/103/details\""), "{index_html}");

    let switched = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/view")
                .header("HX-Request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("view=reel&query=&unwatched=false"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(switched.status(), 200);
    let set_cookie = switched.headers()["set-cookie"].to_str().unwrap().to_owned();
    assert!(set_cookie.starts_with("janus_watchlist_view=reel;"), "{set_cookie}");
    let switched_html = body(switched).await;
    assert!(switched_html.contains("data-view=\"reel\""), "{switched_html}");
    assert!(switched_html.contains("class=\"queue-pick\""), "{switched_html}");
    assert!(!switched_html.contains("class=\"index-accordion\""), "{switched_html}");

    let reel_page = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41")
                .header("cookie", "janus_watchlist_view=reel")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reel_page.status(), 200);
    assert_eq!(reel_page.headers()["vary"], "Cookie, Referer");
    let reel_html = body(reel_page).await;
    assert!(reel_html.contains("data-view=\"reel\""), "{reel_html}");
    assert!(reel_html.contains("class=\"queue-pick\""), "{reel_html}");
    assert!(!reel_html.contains("class=\"index-accordion\""), "{reel_html}");

    let reel_watched_run = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/watched-run?start=102")
                .header("cookie", "janus_watchlist_view=reel")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reel_watched_run.status(), 200);
    let run_html = body(reel_watched_run).await;
    assert!(run_html.contains("class=\"queue-pick\""), "{run_html}");
    assert!(!run_html.contains("class=\"index-accordion\""), "{run_html}");

    let details = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/items/101/details")
                .header("HX-Request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(details.status(), 200);
    let details_html = body(details).await;
    assert!(details_html.contains("class=\"index-panel-body\""), "{details_html}");
    assert!(details_html.contains("class=\"index-details\""), "{details_html}");

    let missing_details = app
        .oneshot(Request::builder().uri("/watchlists/41/items/999999/details").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(missing_details.status(), 404);
}

#[tokio::test]
async fn focus_selection_handles_up_next_watched_previous_missing_item_and_query() {
    let app = janus_v2::database_router(seeded_memory_db().await);

    // Focusing the first unwatched item shows the Up next badge.
    let first_unwatched = app
        .clone()
        .oneshot(Request::builder().uri("/watchlists/41/focus/101?focus=103").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(first_unwatched.status(), 200);
    let first_html = body(first_unwatched).await;
    assert!(first_html.contains("class=\"up-next\""), "{first_html}");

    // Focusing a later unwatched item does not show Up next.
    let later_unwatched = app
        .clone()
        .oneshot(Request::builder().uri("/watchlists/41/focus/103?focus=101").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(later_unwatched.status(), 200);
    let later_html = body(later_unwatched).await;
    assert!(!later_html.contains("class=\"up-next\""), "{later_html}");

    // Previous focus on a watched item while unwatched=true still emits both OOB buttons.
    let watched_previous = app
        .clone()
        .oneshot(
            Request::builder().uri("/watchlists/41/focus/103?focus=102&unwatched=true").body(Body::empty()).unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(watched_previous.status(), 200);
    let watched_html = body(watched_previous).await;
    assert!(watched_html.contains("id=\"focus-item-102\""), "{watched_html}");
    assert!(watched_html.contains("id=\"focus-item-103\""), "{watched_html}");
    assert_eq!(watched_html.matches("class=\"queue-pick\"").count(), 2);

    // Missing item falls back to default focus with a disabled timeline-focus input.
    let missing_item = app
        .clone()
        .oneshot(Request::builder().uri("/watchlists/41/focus/999999?focus=103").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(missing_item.status(), 200);
    let missing_html = body(missing_item).await;
    assert!(missing_html.contains("name=\"focus\" value=\"101\" disabled"), "{missing_html}");
    assert!(missing_html.contains("id=\"focus-item-103\""), "{missing_html}");
    assert!(missing_html.contains("id=\"focus-item-101\""), "{missing_html}");

    // Query filters the default previous focus when focus query param is absent.
    let filtered_default = app
        .oneshot(Request::builder().uri("/watchlists/41/focus/103?query=Last").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(filtered_default.status(), 200);
    let filtered_html = body(filtered_default).await;
    assert!(filtered_html.contains("id=\"focus-item-103\""), "{filtered_html}");
    assert!(!filtered_html.contains("id=\"focus-item-101\""), "{filtered_html}");
    assert_eq!(filtered_html.matches("class=\"queue-pick\"").count(), 1);
}

#[tokio::test]
async fn watchlist_detail_revision_etag_revalidates_and_invalidates_across_mutations() {
    use axum::http::{StatusCode, header};
    use http_body_util::BodyExt as _;
    use std::io::Read as _;

    let database = seeded_memory_db().await;
    let app = janus_v2::database_router(database.clone());

    let first = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41")
                .header(header::ACCEPT_ENCODING, "br, gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    assert_eq!(first.headers()[header::CONTENT_ENCODING], "br");
    assert_eq!(first.headers()[header::CACHE_CONTROL], "no-cache");
    assert_eq!(first.headers()[header::VARY], "Cookie, Referer");
    let etag = first.headers()[header::ETAG].to_str().unwrap().to_owned();
    let compressed = first.into_body().collect().await.unwrap().to_bytes();
    let mut decoded = String::new();
    brotli::Decompressor::new(compressed.as_ref(), 4096).read_to_string(&mut decoded).unwrap();
    assert!(decoded.contains("Last"), "{decoded}");

    // Matching If-None-Match returns 304 Not Modified with empty body.
    let cached = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41")
                .header(header::ACCEPT_ENCODING, "br, gzip")
                .header(header::IF_NONE_MATCH, &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cached.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(cached.headers()[header::ETAG].to_str().unwrap(), etag);
    assert_eq!(cached.headers()[header::CACHE_CONTROL], "no-cache");
    assert_eq!(cached.headers()[header::VARY], "Cookie, Referer");
    assert!(cached.headers().get(header::CONTENT_ENCODING).is_none());
    assert!(cached.into_body().collect().await.unwrap().to_bytes().is_empty());

    // Changing view cookie or filters invalidates the ETag.
    let reel = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41")
                .header(header::COOKIE, "janus_watchlist_view=reel")
                .header(header::IF_NONE_MATCH, &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reel.status(), StatusCode::OK);
    assert_ne!(reel.headers()[header::ETAG].to_str().unwrap(), etag);

    // Editing an item title (which leaves watchlists.updated_at and counts unchanged) invalidates ETag.
    let edited = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/101")
                .header("HX-Request", "true")
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from("title=Renamed+First"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(edited.status(), StatusCode::OK);

    let after_edit = app
        .clone()
        .oneshot(
            Request::builder().uri("/watchlists/41").header(header::IF_NONE_MATCH, &etag).body(Body::empty()).unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(after_edit.status(), StatusCode::OK);
    let etag_after_edit = after_edit.headers()[header::ETAG].to_str().unwrap().to_owned();
    assert_ne!(etag_after_edit, etag);
    assert!(body(after_edit).await.contains("Renamed First"));

    // Reordering items (which leaves watchlists.updated_at and counts unchanged) invalidates ETag.
    let reordered = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/reorder")
                .header("HX-Request", "true")
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from("movedItemId=103&referenceItemId=101&position=before"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reordered.status(), StatusCode::OK);

    let after_reorder = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41")
                .header(header::IF_NONE_MATCH, &etag_after_edit)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(after_reorder.status(), StatusCode::OK);
    let etag_after_reorder = after_reorder.headers()[header::ETAG].to_str().unwrap().to_owned();
    assert_ne!(etag_after_reorder, etag_after_edit);

    // Deleting the watchlist returns 404 even when the client sends the previous ETag.
    let lists = janus_v2::Watchlists(database);
    assert_eq!(lists.delete_watchlist(41).await.unwrap(), janus_v2::DeleteOutcome::Deleted);
    let after_delete = app
        .oneshot(
            Request::builder()
                .uri("/watchlists/41")
                .header(header::IF_NONE_MATCH, &etag_after_reorder)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(after_delete.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn watchlist_detail_preloads_w500_cover_poster_for_up_next_item() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};

    let database = seeded_memory_db().await;
    database
        .execute_raw(Statement::from_string(
            DbBackend::Sqlite,
            "UPDATE watchlist_items SET poster_path = '/hero.jpg' WHERE id = 101".to_owned(),
        ))
        .await
        .unwrap();
    let app = janus_v2::database_router(database);
    let response = app.oneshot(Request::builder().uri("/watchlists/41").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(response.status(), 200);
    let html = body(response).await;
    assert!(
        html.contains(
            r#"<link rel="preload" as="image" href="https://image.tmdb.org/t/p/w500/hero.jpg" fetchpriority="high" />"#
        ),
        "{html}"
    );
    assert!(html.contains(r#"src="https://image.tmdb.org/t/p/w500/hero.jpg""#), "{html}");
}

#[tokio::test]
async fn watchlist_detail_opens_first_index_accordion_from_thumbnail_referer_and_view_switch() {
    use axum::http::header;

    let app = janus_v2::database_router(seeded_memory_db().await);

    let direct =
        app.clone().oneshot(Request::builder().uri("/watchlists/41").body(Body::empty()).unwrap()).await.unwrap();
    let direct_etag = direct.headers()[header::ETAG].to_str().unwrap().to_owned();
    assert_eq!(direct.headers()[header::VARY], "Cookie, Referer");
    let direct_html = body(direct).await;
    assert!(!direct_html.contains(r#"<details class="index-accordion" open>"#), "{direct_html}");

    let search = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41")
                .header(header::HOST, "localhost")
                .header(header::REFERER, "http://localhost/search?watchlist=41")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let search_html = body(search).await;
    assert!(!search_html.contains(r#"<details class="index-accordion" open>"#), "{search_html}");

    for referer in [
        "http://localhost/",
        "http://localhost/watchlists",
        "http://localhost/rotations/custom/6",
        "http://localhost/wrapped/2026",
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/watchlists/41")
                    .header(header::HOST, "localhost")
                    .header(header::REFERER, referer)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let etag = response.headers()[header::ETAG].to_str().unwrap().to_owned();
        assert_ne!(etag, direct_etag, "open and closed responses must have distinct ETags for {referer}");
        let html = body(response).await;
        assert!(html.contains(r#"<details class="index-accordion" open>"#), "expected open for {referer}: {html}");
    }

    let reload = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41")
                .header(header::HOST, "localhost")
                .header(header::REFERER, "http://localhost/watchlists")
                .header(header::CACHE_CONTROL, "max-age=0")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(!body(reload).await.contains(r#"<details class="index-accordion" open>"#));

    let htmx_refresh = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41")
                .header(header::HOST, "localhost")
                .header(header::REFERER, "http://localhost/watchlists")
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(!body(htmx_refresh).await.contains(r#"<details class="index-accordion" open>"#));

    let switch_index = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/view")
                .header("hx-request", "true")
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from("view=index&query=&unwatched=true"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(switch_index.status(), 200);
    assert!(body(switch_index).await.contains(r#"<details class="index-accordion" open>"#));
}
