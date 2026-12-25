use crate::common;

use axum::{body::Body, http::Request};
use common::{body, seeded_memory_db};
use tower::ServiceExt;

#[tokio::test]
async fn focus_selection_returns_only_changed_buttons_and_handles_missing_watchlist() {
    let app = janus_v2::database_router(seeded_memory_db().await);
    let response = app
        .clone()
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
    assert!(html.contains("id=\"focus-item-101\"") && html.contains("id=\"focus-item-103\""));
    assert_eq!(html.matches("class=\"queue-pick\"").count(), 2);
    assert_eq!(html.matches("hx-swap-oob=\"outerHTML\"").count(), 2);
    assert!(!html.contains("class=\"timeline\"") && !html.contains("<article") && !html.contains("<html"));

    let same = app
        .clone()
        .oneshot(Request::builder().uri("/watchlists/41/focus/103?focus=103&query=Last").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let same_html = body(same).await;
    assert_eq!(same_html.matches("class=\"queue-pick\"").count(), 1);
    assert!(same_html.contains("aria-pressed=\"true\""));

    let missing =
        app.oneshot(Request::builder().uri("/watchlists/9999/focus/103").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(missing.status(), 404);
}

#[tokio::test]
async fn watched_reorder_and_automatic_focus_preserve_selected_state() {
    let app = janus_v2::database_router(seeded_memory_db().await);
    let page =
        app.clone().oneshot(Request::builder().uri("/watchlists/41").body(Body::empty()).unwrap()).await.unwrap();
    assert!(body(page).await.contains("name=\"focus\" value=\"101\" disabled"));

    let selected = app
        .clone()
        .oneshot(Request::builder().uri("/watchlists/41/focus/103").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let selected_html = body(selected).await;
    assert!(selected_html.contains("id=\"focus-item-101\"") && selected_html.contains("id=\"focus-item-103\""));
    assert_eq!(selected_html.matches("aria-pressed=\"true\"").count(), 1);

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
async fn view_cookie_and_htmx_switch_split_index_and_reel_markup() {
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

    let index_response =
        app.clone().oneshot(Request::builder().uri("/watchlists/41").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(index_response.status(), 200);
    assert_eq!(index_response.headers()["vary"], "Cookie, Referer");
    let index_html = body(index_response).await;
    assert!(index_html.contains("data-view=\"index\""));
    assert!(!index_html.contains("class=\"queue-pick\""));
    assert!(index_html.contains("data-cover-row"));
    assert!(index_html.contains(r#"<details class="index-accordion">"#));
    assert!(!index_html.contains(r#"class="index-accordion" open"#));
    assert!(index_html.contains(
        r#"<link rel="preload" as="image" href="https://image.tmdb.org/t/p/w500/hero.jpg" fetchpriority="high" />"#
    ));
    assert!(index_html.contains(r#"src="https://image.tmdb.org/t/p/w500/hero.jpg""#));
    assert!(!index_html.contains("hx-get=\"/watchlists/41/items/101/details\""));
    assert!(index_html.contains("hx-get=\"/watchlists/41/items/103/details\""));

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
    assert!(switched.headers()["set-cookie"].to_str().unwrap().starts_with("janus_watchlist_view=reel;"));
    let switched_html = body(switched).await;
    assert!(switched_html.contains("data-view=\"reel\"") && switched_html.contains("class=\"queue-pick\""));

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
    assert_eq!(reel_page.headers()["vary"], "Cookie, Referer");
    assert!(body(reel_page).await.contains("data-view=\"reel\""));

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
    let run_html = body(reel_watched_run).await;
    assert!(run_html.contains("class=\"queue-pick\"") && !run_html.contains("class=\"index-accordion\""));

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
    let details_html = body(details).await;
    assert!(details_html.contains("class=\"index-panel-body\"") && details_html.contains("class=\"index-details\""));

    let missing_details = app
        .oneshot(Request::builder().uri("/watchlists/41/items/999999/details").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(missing_details.status(), 404);
}

#[tokio::test]
async fn focus_selection_handles_up_next_watched_previous_missing_item_and_query() {
    let app = janus_v2::database_router(seeded_memory_db().await);

    let first_unwatched = app
        .clone()
        .oneshot(Request::builder().uri("/watchlists/41/focus/101?focus=103").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert!(body(first_unwatched).await.contains("class=\"up-next\""));

    let later_unwatched = app
        .clone()
        .oneshot(Request::builder().uri("/watchlists/41/focus/103?focus=101").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert!(!body(later_unwatched).await.contains("class=\"up-next\""));

    let watched_previous = app
        .clone()
        .oneshot(
            Request::builder().uri("/watchlists/41/focus/103?focus=102&unwatched=true").body(Body::empty()).unwrap(),
        )
        .await
        .unwrap();
    let watched_html = body(watched_previous).await;
    assert!(watched_html.contains("id=\"focus-item-102\"") && watched_html.contains("id=\"focus-item-103\""));
    assert_eq!(watched_html.matches("class=\"queue-pick\"").count(), 2);

    let missing_item = app
        .clone()
        .oneshot(Request::builder().uri("/watchlists/41/focus/999999?focus=103").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let missing_html = body(missing_item).await;
    assert!(missing_html.contains("name=\"focus\" value=\"101\" disabled"));
    assert!(missing_html.contains("id=\"focus-item-103\"") && missing_html.contains("id=\"focus-item-101\""));

    let filtered_default = app
        .oneshot(Request::builder().uri("/watchlists/41/focus/103?query=Last").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let filtered_html = body(filtered_default).await;
    assert!(filtered_html.contains("id=\"focus-item-103\"") && !filtered_html.contains("id=\"focus-item-101\""));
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
    assert!(cached.headers().get(header::CONTENT_ENCODING).is_none());
    assert!(cached.into_body().collect().await.unwrap().to_bytes().is_empty());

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
async fn watchlist_detail_opens_first_index_accordion_from_thumbnail_referer_and_view_switch() {
    use axum::http::header;

    let app = janus_v2::database_router(seeded_memory_db().await);

    let direct =
        app.clone().oneshot(Request::builder().uri("/watchlists/41").body(Body::empty()).unwrap()).await.unwrap();
    let direct_etag = direct.headers()[header::ETAG].to_str().unwrap().to_owned();
    assert_eq!(direct.headers()[header::VARY], "Cookie, Referer");
    assert!(!body(direct).await.contains(r#"<details class="index-accordion" open>"#));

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
    assert!(!body(search).await.contains(r#"<details class="index-accordion" open>"#));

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
        assert!(
            body(response).await.contains(r#"<details class="index-accordion" open>"#),
            "expected open for {referer}"
        );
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
