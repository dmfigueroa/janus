use crate::common::seeded_memory_db;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use janus_v2::integrations::tmdb::{FixtureBody, FixtureRoute, FixtureTransport, TmdbClient};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

struct Harness {
    database: DatabaseConnection,
    transport: FixtureTransport,
    app: axum::Router,
}

impl Harness {
    async fn new(routes: Vec<FixtureRoute>) -> Self {
        let transport = FixtureTransport::new(routes);
        let database = seeded_memory_db().await;
        let app = janus_v2::database_router_with(
            database.clone(),
            Arc::new(TmdbClient::with_key(transport.clone(), Some("fixture-key".into()))),
        );
        Self { database, transport, app }
    }
}

fn fight_club() -> Value {
    json!({
        "page": 9, "total_pages": 3, "total_results": 41,
        "results": [{
            "id": 550, "title": "Fight Club", "poster_path": "/fight-club.jpg", "backdrop_path": "/backdrop.jpg",
            "release_date": "1999-10-15", "vote_average": 8.4, "overview": "An insomniac office worker forms an underground club."
        }]
    })
}

fn movie(title: &str) -> Value {
    json!({"title": title, "poster_path": "/canonical-poster.jpg", "release_date": "2024-02-03", "vote_average": 8.7, "runtime": 127})
}

async fn send(
    app: &axum::Router,
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (StatusCode, axum::http::HeaderMap, String) {
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let response = app.clone().oneshot(builder.body(Body::from(body.to_owned())).unwrap()).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8(bytes.to_vec()).unwrap())
}

async fn query(database: &DatabaseConnection, sql: &str) -> Vec<sea_orm::QueryResult> {
    database.query_all_raw(Statement::from_sql_and_values(DbBackend::Sqlite, sql, vec![])).await.unwrap()
}

#[tokio::test]
async fn search_web_nav_shell_no_tmdb_calls() {
    let harness = Harness::new(vec![]).await;
    let (status, _, lists) = send(&harness.app, "GET", "/watchlists", &[], "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(lists.contains("href=\"/search\"") && lists.contains("aria-current=\"page\""));

    let (status, _, page) = send(&harness.app, "GET", "/search", &[], "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        page.contains("Discover")
            && page.contains("hx-get=\"/search\"")
            && page.contains("id=\"search-preferred-watchlist\"")
    );
    assert!(page.contains("/static/search-sheet-swipe.js") && page.contains("/static/search-picker.js"));
    assert!(page.contains("Anime and manga categories are deprecated while we revisit provider data quality."));
    assert_eq!(harness.transport.calls().len(), 0);
}

#[tokio::test]
async fn search_web_htmx_and_json_movie_results() {
    let harness = Harness::new(vec![FixtureRoute {
        path_contains: "/search/movie".into(),
        body: FixtureBody::Json(fight_club()),
    }])
    .await;
    let (status, _, fragment) = send(
        &harness.app,
        "GET",
        "/search?query=fight%20club&type=movie&page=2",
        &[("hx-request", "true"), ("hx-target", "search-results")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !fragment.contains("<!doctype")
            && fragment.contains("Fight Club")
            && fragment.contains("id=\"search-more\"")
            && fragment.contains("page=3")
    );

    let (status, _, json_body) =
        send(&harness.app, "GET", "/search?query=fight%20club&type=movie", &[("accept", "application/json")], "").await;
    assert_eq!(status, StatusCode::OK);
    let payload: Value = serde_json::from_str(&json_body).unwrap();
    assert_eq!(
        (payload["success"].as_bool(), payload["totalResults"].as_i64(), payload["results"][0]["providerId"].as_str()),
        (Some(true), Some(41), Some("550"))
    );
}

#[tokio::test]
async fn search_web_unavailable_and_deprecated_outcomes() {
    let harness = Harness::new(vec![FixtureRoute {
        path_contains: "/search/tv".into(),
        body: FixtureBody::Json(json!({"invalid": true})),
    }])
    .await;
    let (_, _, game) = send(
        &harness.app,
        "GET",
        "/search?query=zelda&type=game",
        &[("hx-request", "true"), ("hx-target", "search-results")],
        "",
    )
    .await;
    assert!(
        game.contains("Search is temporarily unavailable for this media type. Please try again later.")
            && game.contains("role=\"alert\"")
    );

    let (_, _, anime) = send(
        &harness.app,
        "GET",
        "/search?query=naruto&type=anime",
        &[("hx-request", "true"), ("hx-target", "search-screen")],
        "",
    )
    .await;
    assert!(anime.contains("Please switch to Movies, TV, Games, Books, or Comics."));

    let (_, _, unavailable) =
        send(&harness.app, "GET", "/search?query=show&type=tv", &[("accept", "application/json")], "").await;
    let rejected: Value = serde_json::from_str(&unavailable).unwrap();
    assert_eq!(rejected["code"], json!("provider_unavailable"));
}

#[tokio::test]
async fn search_web_detail_sheet_tv_markup() {
    let harness = Harness::new(vec![]).await;
    let (status, _, detail) = send(
        &harness.app,
        "GET",
        "/search/detail?provider=tmdb&providerId=1399&mediaType=tv&title=Canonical%20Show&year=2024&overview=A%20show&poster=https%3A%2F%2Fimage.tmdb.org%2Ft%2Fp%2Fw500%2Fshow.jpg",
        &[("hx-request", "true")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    for marker in [
        "Canonical Show",
        "TV Series",
        "data-order=\"custom\"",
        "id=\"search-insertion\"",
        "hx-post=\"/search/add\"",
        "id=\"search-watchlist-options\"",
        "data-anticipated",
        "value=\"end\" checked",
    ] {
        assert!(detail.contains(marker), "{marker}");
    }
    assert_eq!(harness.transport.calls().len(), 0);
}

#[tokio::test]
async fn search_web_detail_anticipates_last_added_explicit_context_and_single_list() {
    let harness = Harness::new(vec![]).await;
    harness
        .database
        .execute_unprepared("UPDATE watchlists SET created_at = '2020-01-01 00:00:00', last_item_added_at = NULL")
        .await
        .unwrap();
    harness
        .database
        .execute_unprepared("UPDATE watchlists SET created_at = '2020-01-02 00:00:00' WHERE id = 41")
        .await
        .unwrap();
    harness
        .database
        .execute_unprepared("UPDATE watchlists SET last_item_added_at = '2020-01-03 00:00:00' WHERE id = 42")
        .await
        .unwrap();

    let (_, _, detail) = send(
        &harness.app,
        "GET",
        "/search/detail?provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club&year=1999",
        &[("hx-request", "true")],
        "",
    )
    .await;
    let custom_option = detail.find("value=\"41\"").unwrap();
    let release_option = detail.find("value=\"42\"").unwrap();
    assert!(release_option < custom_option && detail[release_option..custom_option].contains("data-anticipated"));

    let (_, _, explicit_detail) = send(
        &harness.app,
        "GET",
        "/search/detail?provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club&year=1999&watchlist=41",
        &[("hx-request", "true")],
        "",
    )
    .await;
    assert!(explicit_detail[explicit_detail.find("value=\"41\"").unwrap()..].contains("data-anticipated"));

    let (_, _, filtered) =
        send(&harness.app, "GET", "/search/watchlists?q=caf%C3%A9&watchlistId=41", &[("hx-request", "true")], "").await;
    assert!(filtered.contains("value=\"41\"") && !filtered.contains("value=\"42\""));

    harness.database.execute_unprepared("DELETE FROM watchlists WHERE id = 41").await.unwrap();
    let (_, _, single_detail) = send(
        &harness.app,
        "GET",
        "/search/detail?provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club&year=1999",
        &[("hx-request", "true")],
        "",
    )
    .await;
    assert!(single_detail.contains("search-add-single") && !single_detail.contains("search-watchlist-picker"));
}

#[tokio::test]
async fn search_web_contextual_watchlist_enables_quick_add_and_preserves_context() {
    let harness = Harness::new(vec![
        FixtureRoute { path_contains: "/search/movie".into(), body: FixtureBody::Json(fight_club()) },
        FixtureRoute { path_contains: "/movie/550".into(), body: FixtureBody::Json(movie("Canonical Movie Title")) },
    ])
    .await;
    let (_, _, page) = send(&harness.app, "GET", "/search?query=fight%20club&type=movie&watchlist=41", &[], "").await;
    assert!(
        page.contains("id=\"search-context\"")
            && page.contains("class=\"search-quick-add\"")
            && page.contains("hx-include=\"#search-active-watchlist\"")
    );

    let (_, headers, quick_ok) = send(&harness.app, "POST", "/search/add", &[("content-type", "application/x-www-form-urlencoded"), ("hx-request", "true")], "watchlistId=41&provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club&insertionPosition=end&quickAdd=true").await;
    assert_eq!(headers["hx-reswap"], "none");
    assert!(quick_ok.contains("Added to watchlist"));

    let (_, _, quick_err) = send(&harness.app, "POST", "/search/add", &[("content-type", "application/x-www-form-urlencoded"), ("hx-request", "true")], "watchlistId=999&provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club&insertionPosition=end&quickAdd=true").await;
    assert!(quick_err.contains("Watchlist not found."));
}

#[tokio::test]
async fn search_web_add_success_duplicate_and_error_responses() {
    let harness = Harness::new(vec![
        FixtureRoute { path_contains: "/movie/550".into(), body: FixtureBody::Json(movie("Canonical Movie Title")) },
        FixtureRoute { path_contains: "/movie/552".into(), body: FixtureBody::Json(json!({"invalid": true})) },
    ])
    .await;

    let (status, _, missing) = send(&harness.app, "POST", "/search/add", &[("content-type", "application/json"), ("accept", "application/json")], &json!({"watchlistId": 999, "provider": "tmdb", "providerId": "550", "mediaType": "movie", "title": "Fight Club"}).to_string()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(serde_json::from_str::<Value>(&missing).unwrap()["code"], "not_found");

    let (_, _, choice) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[("content-type", "application/x-www-form-urlencoded"), ("hx-request", "true")],
        "watchlistId=41&provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club",
    )
    .await;
    assert!(choice.contains("Choose where to insert this item in the custom order."));

    let (_, headers, added) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[("content-type", "application/x-www-form-urlencoded"), ("hx-request", "true")],
        "watchlistId=42&provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club",
    )
    .await;
    assert_eq!(headers["hx-reswap"], "none");
    assert!(added.contains("Added to watchlist"));
    assert_eq!(harness.transport.calls().len(), 1);

    let (_, _, dup) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[("content-type", "application/json"), ("accept", "application/json")],
        &json!({"watchlistId": 42, "provider": "tmdb", "providerId": "550", "mediaType": "movie"}).to_string(),
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&dup).unwrap()["code"], "duplicate");
    assert_eq!(harness.transport.calls().len(), 1);

    let (status, _, unavail) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[("content-type", "application/json"), ("accept", "application/json")],
        &json!({"watchlistId": 42, "provider": "tmdb", "providerId": "552", "mediaType": "movie"}).to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(serde_json::from_str::<Value>(&unavail).unwrap()["code"], "provider_unavailable");

    let (status, _, bad_ref) = send(&harness.app, "POST", "/search/add", &[("content-type", "application/json"), ("accept", "application/json")], &json!({"watchlistId": 41, "provider": "tmdb", "providerId": "550", "mediaType": "movie", "insertionPosition": "before"}).to_string()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(serde_json::from_str::<Value>(&bad_ref).unwrap()["code"], "invalid_reference");
}

#[tokio::test]
async fn search_web_custom_item_entry_points_and_single_step_add() {
    let harness = Harness::new(vec![]).await;
    let (_, _, form_html) = send(
        &harness.app,
        "GET",
        "/search/custom?query=Local%20Screening&type=book&watchlist=41",
        &[("hx-request", "true")],
        "",
    )
    .await;
    let marker = "name=\"providerId\" value=\"";
    let start = form_html.find(marker).unwrap() + marker.len();
    let retry_id = &form_html[start..form_html[start..].find('"').unwrap() + start];
    assert!(retry_id.starts_with("custom-"));

    let (_, _, bad_title) = send(
        &harness.app,
        "POST",
        "/search/custom",
        &[("content-type", "application/x-www-form-urlencoded"), ("hx-request", "true")],
        &format!("providerId={retry_id}&title=%20%20&mediaType=book&year=2026&watchlistId=41"),
    )
    .await;
    assert!(bad_title.contains("Title is required."));

    let submit_body = format!(
        "providerId={retry_id}&title=Local%20Screening&mediaType=book&year=2026-05-14&overview=Hand%20picked&watchlistId=41&insertionPosition=beginning"
    );
    let (_, headers, notice) = send(
        &harness.app,
        "POST",
        "/search/custom",
        &[("content-type", "application/x-www-form-urlencoded"), ("hx-request", "true")],
        &submit_body,
    )
    .await;
    assert!(
        headers["hx-trigger"].to_str().unwrap().contains("custom-item-created")
            && notice.contains("Added to watchlist")
    );

    let (_, _, retry) = send(
        &harness.app,
        "POST",
        "/search/custom",
        &[("content-type", "application/x-www-form-urlencoded"), ("hx-request", "true")],
        &submit_body,
    )
    .await;
    assert!(retry.contains("Already in watchlist"));
    let count = query(
        &harness.database,
        "SELECT count(*) AS total FROM watchlist_items WHERE watchlist_id = 41 AND title = 'Local Screening'",
    )
    .await;
    assert_eq!(count[0].try_get::<i64>("", "total").unwrap(), 1);
}

#[tokio::test]
async fn search_web_detail_opens_after_swap_and_add_syncs_preferred_and_scoped_context() {
    let harness = Harness::new(vec![FixtureRoute {
        path_contains: "/movie/550".into(),
        body: FixtureBody::Json(movie("Fight Club")),
    }])
    .await;
    let (_, detail_headers, detail_body) = send(
        &harness.app,
        "GET",
        "/search/detail?provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club",
        &[("hx-request", "true")],
        "",
    )
    .await;
    assert_eq!(detail_headers["hx-trigger-after-swap"], "{\"dialog-open\":\"#search-dialog\"}");
    assert!(detail_body.contains("data-search-target-name"));

    let (_, headers, body) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("hx-request", "true"),
            ("hx-current-url", "http://127.0.0.1/search?query=fight+club&type=movie&page=1&watchlist=42"),
        ],
        "watchlistId=41&provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club&insertionPosition=end",
    )
    .await;
    assert_eq!(headers["hx-replace-url"], "/search?query=fight+club&type=movie&page=1&watchlist=41");
    assert!(body.contains("id=\"search-preferred-watchlist\"") && body.contains("id=\"search-context\""));

    let (_, dup_headers, dup_body) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("hx-request", "true"),
            ("hx-current-url", "http://127.0.0.1/search?query=fight+club"),
        ],
        "watchlistId=41&provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club&insertionPosition=end",
    )
    .await;
    assert!(
        dup_headers.get("hx-replace-url").is_none()
            && dup_body.contains("Already in watchlist")
            && !dup_body.contains("id=\"search-context\"")
    );
}

#[tokio::test]
async fn search_web_stamp_last_added_beats_same_second_and_iso_timestamps() {
    let harness = Harness::new(vec![FixtureRoute {
        path_contains: "/movie/550".into(),
        body: FixtureBody::Json(movie("Fight Club")),
    }])
    .await;
    harness.database.execute_unprepared("UPDATE watchlists SET created_at = '2026-12-16T00:00:00Z', last_item_added_at = '2026-12-16T00:00:00Z' WHERE id = 42").await.unwrap();
    let (status, _, _) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[("content-type", "application/x-www-form-urlencoded"), ("hx-request", "true")],
        "watchlistId=41&provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club&insertionPosition=end",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, _, detail) = send(
        &harness.app,
        "GET",
        "/search/detail?provider=tmdb&providerId=603&mediaType=movie&title=The%20Matrix",
        &[("hx-request", "true")],
        "",
    )
    .await;
    assert!(detail[..detail.find("id=\"search-watchlist-options\"").unwrap()].contains("Café"));
}
