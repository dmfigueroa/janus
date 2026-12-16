//! `/search` HTML and JSON: TMDB hits, non-calling outcomes, and watchlist adds.

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use janus_v2::integrations::tmdb::{FixtureBody, FixtureRoute, FixtureTransport, TmdbClient};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use tower::ServiceExt;

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn v1() -> Self {
        let path = std::env::temp_dir().join(format!(
            "janus-v2-search-web-{}-{}.db",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let status = Command::new(std::env::var("JANUS_TEST_NODE").unwrap_or("node".into()))
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/create_v1_fixture.cjs"
            ))
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success(), "v1 fixture creation failed");
        Self(path)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let mut wal = self.0.as_os_str().to_os_string();
        wal.push("-wal");
        let _ = std::fs::remove_file(wal);
        let mut shm = self.0.as_os_str().to_os_string();
        shm.push("-shm");
        let _ = std::fs::remove_file(shm);
    }
}

struct Harness {
    database: DatabaseConnection,
    transport: FixtureTransport,
    app: axum::Router,
    _fixture: Fixture,
}

impl Harness {
    async fn new(routes: Vec<FixtureRoute>) -> Self {
        let fixture = Fixture::v1();
        let transport = FixtureTransport::new(routes);
        let database = janus_v2::open_database(&fixture.0).await.unwrap();
        let app = janus_v2::database_router_with(
            database.clone(),
            Arc::new(TmdbClient::with_key(
                transport.clone(),
                Some("fixture-key".into()),
            )),
        );
        Self {
            database,
            transport,
            app,
            _fixture: fixture,
        }
    }
}

fn fight_club() -> Value {
    json!({
        "page": 9,
        "total_pages": 3,
        "total_results": 41,
        "results": [{
            "id": 550,
            "title": "Fight Club",
            "poster_path": "/fight-club.jpg",
            "backdrop_path": "/backdrop.jpg",
            "release_date": "1999-10-15",
            "vote_average": 8.4,
            "overview": "An insomniac office worker forms an underground club."
        }]
    })
}

fn movie(title: &str) -> Value {
    json!({
        "title": title,
        "poster_path": "/canonical-poster.jpg",
        "release_date": "2024-02-03",
        "vote_average": 8.7,
        "runtime": 127
    })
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
    let response = app
        .clone()
        .oneshot(builder.body(Body::from(body.to_owned())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8(bytes.to_vec()).unwrap())
}

async fn query(database: &DatabaseConnection, sql: &str) -> Vec<sea_orm::QueryResult> {
    database
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            sql,
            vec![],
        ))
        .await
        .unwrap()
}

#[tokio::test]
async fn search_web_nav_shell_no_tmdb_calls() {
    let harness = Harness::new(vec![]).await;

    let (status, _, lists) = send(&harness.app, "GET", "/watchlists", &[], "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(lists.contains("href=\"/watchlists\""));
    assert!(lists.contains("aria-current=\"page\""));
    assert!(lists.contains("href=\"/search\""));
    assert!(
        !lists.contains("href=\"/search\"\n    aria-current=\"page\""),
        "search is not the current destination on the watchlist page"
    );

    let (status, _, page) = send(&harness.app, "GET", "/search", &[], "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("Discover"));
    assert!(page.contains("Find movies, shows, games, books, and comics."));
    assert!(page.contains(
        "Anime and manga categories are deprecated while we revisit provider data quality."
    ));
    assert!(page.contains("Enter a search term to find media."));
    assert!(page.contains("href=\"/search\""));
    assert!(page.contains("aria-current=\"page\""));
    assert!(page.contains("hx-get=\"/search\""));
    assert!(page.contains("hx-include=\"#search-query, #search-active-watchlist\""));
    assert!(page.contains("hx-target=\"#search-results\""));
    assert!(page.contains("hx-sync=\"#search-screen:replace\""));
    assert!(page.contains("Movies"));
    assert!(page.contains("aria-selected=\"true\""));
    assert!(page.contains("/static/search-sheet-swipe.js"));
    assert!(page.contains("/static/search-picker.js"));
    assert!(page.contains("id=\"search-preferred-watchlist\""));
    assert!(page.contains("type=\"module\""));
    assert_eq!(harness.transport.calls().len(), 0);
}

#[tokio::test]
async fn search_web_htmx_movie_page2_fragment() {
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
    assert!(!fragment.contains("<!doctype"));
    assert!(fragment.contains("Fight Club"));
    assert!(fragment.contains("1999"));
    assert!(fragment.contains("8.4"));
    assert!(fragment.contains("https://image.tmdb.org/t/p/w500/fight-club.jpg"));
    assert!(fragment.contains("id=\"search-more\""));
    assert!(fragment.contains("hx-trigger=\"revealed\""));
    assert!(fragment.contains("hx-select=\".search-hit, #search-more, #search-end\""));
    assert!(fragment.contains("page=3"));
    assert!(!fragment.contains(">Previous<"));
    assert!(!fragment.contains(">Next<"));
    assert!(fragment.contains("hx-get=\"/search/detail\""));
    assert_eq!(harness.transport.calls().len(), 1);
    assert!(harness.transport.calls()[0].url.contains("page=2"));
}

#[tokio::test]
async fn search_web_json_movie_results() {
    let harness = Harness::new(vec![FixtureRoute {
        path_contains: "/search/movie".into(),
        body: FixtureBody::Json(fight_club()),
    }])
    .await;

    let (status, _, json_body) = send(
        &harness.app,
        "GET",
        "/search?query=fight%20club&type=movie",
        &[("accept", "application/json")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let payload: Value = serde_json::from_str(&json_body).unwrap();
    assert_eq!(payload["success"], json!(true));
    assert_eq!(payload["page"], json!(1));
    assert_eq!(payload["totalPages"], json!(3));
    assert_eq!(payload["totalResults"], json!(41));
    assert_eq!(payload["results"][0]["title"], json!("Fight Club"));
    assert_eq!(payload["results"][0]["provider"], json!("tmdb"));
    assert_eq!(payload["results"][0]["providerId"], json!("550"));
    assert_eq!(payload["results"][0]["mediaType"], json!("movie"));
    assert_eq!(
        payload["results"][0]["posterImage"],
        json!("https://image.tmdb.org/t/p/w500/fight-club.jpg")
    );
}

#[tokio::test]
async fn search_web_htmx_provider_unavailable_game() {
    let harness = Harness::new(vec![]).await;

    let (status, _, game) = send(
        &harness.app,
        "GET",
        "/search?query=zelda&type=game",
        &[("hx-request", "true"), ("hx-target", "search-results")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(game.contains(
        "Search is temporarily unavailable for this media type. Please try again later."
    ));
    assert!(game.contains("role=\"alert\""));
    assert_eq!(harness.transport.calls().len(), 0);
}

#[tokio::test]
async fn search_web_htmx_deprecated_anime_screen() {
    let harness = Harness::new(vec![]).await;

    let (status, _, anime) = send(
        &harness.app,
        "GET",
        "/search?query=naruto&type=anime",
        &[("hx-request", "true"), ("hx-target", "search-screen")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(anime.contains("Please switch to Movies, TV, Games, Books, or Comics."));
    assert!(anime.contains("id=\"search-screen\""));
    assert!(!anime.contains("<!doctype"));
    assert_eq!(harness.transport.calls().len(), 0);
}

#[tokio::test]
async fn search_web_json_tv_provider_unavailable() {
    let harness = Harness::new(vec![FixtureRoute {
        path_contains: "/search/tv".into(),
        body: FixtureBody::Json(json!({"invalid": true})),
    }])
    .await;

    let (status, _, unavailable) = send(
        &harness.app,
        "GET",
        "/search?query=show&type=tv",
        &[("accept", "application/json")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let rejected: Value = serde_json::from_str(&unavailable).unwrap();
    assert_eq!(
        rejected,
        json!({
            "success": false,
            "code": "provider_unavailable",
            "message": "Search is temporarily unavailable for this media type. Please try again later."
        })
    );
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
    assert!(detail.contains("Canonical Show"));
    assert!(detail.contains("TV Series"));
    assert!(detail.contains("Café"));
    assert!(detail.contains("&#60;collection&#62;"));
    assert!(detail.contains("data-order=\"custom\""));
    assert!(detail.contains("data-order=\"release\""));
    assert!(detail.contains("id=\"search-insertion\""));
    assert!(detail.contains("Insert in custom order"));
    assert!(detail.contains("Beginning"));
    assert!(detail.contains("End"));
    assert!(detail.contains("Adding a TV show"));
    assert!(detail.contains("all available episodes"));
    assert!(detail.contains("hx-post=\"/search/add\""));
    assert!(detail.contains("commandfor=\"search-dialog\""));
    assert!(detail.contains("id=\"search-watchlist-input\""));
    assert!(detail.contains("hx-get=\"/search/watchlists"));
    assert!(detail.contains("id=\"search-watchlist-options\""));
    assert!(detail.contains("name=\"watchlistId\""));
    assert!(detail.contains("search-meta-badge"));
    assert!(detail.contains("search-meta-star"));
    assert!(detail.contains("class=\"search-watchlist-picker\""));
    assert!(detail.contains("Adding to"));
    let options_start = detail.find("id=\"search-watchlist-options\"").unwrap();
    assert!(detail[options_start..].contains("checked"));
    assert!(detail[options_start..].contains("data-anticipated"));
    let insertion_start = detail.find("id=\"search-insertion\"").unwrap();
    assert!(detail[insertion_start..].contains("value=\"end\" checked"));
    assert!(detail.contains("search-add-submit\""));
    assert_eq!(harness.transport.calls().len(), 0);
}

#[tokio::test]
async fn search_web_detail_anticipates_last_added_explicit_context_and_single_list() {
    let harness = Harness::new(vec![]).await;
    harness
        .database
        .execute_unprepared(
            "UPDATE watchlists SET created_at = '2020-01-01 00:00:00', last_item_added_at = NULL",
        )
        .await
        .unwrap();
    harness
        .database
        .execute_unprepared(
            "UPDATE watchlists SET created_at = '2020-01-02 00:00:00' WHERE id = 41",
        )
        .await
        .unwrap();
    harness
        .database
        .execute_unprepared(
            "UPDATE watchlists SET last_item_added_at = '2020-01-03 00:00:00' WHERE id = 42",
        )
        .await
        .unwrap();

    let (status, _, detail) = send(
        &harness.app,
        "GET",
        "/search/detail?provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club&year=1999",
        &[("hx-request", "true")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let custom_option = detail.find("value=\"41\"").unwrap();
    let release_option = detail.find("value=\"42\"").unwrap();
    assert!(release_option < custom_option, "last added list first");
    let release_slice = &detail[release_option..custom_option];
    assert!(
        release_slice.contains("checked") && release_slice.contains("data-anticipated"),
        "most recently added list is anticipated and pre-selected"
    );

    let (status, _, explicit_detail) = send(
        &harness.app,
        "GET",
        "/search/detail?provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club&year=1999&watchlist=41",
        &[("hx-request", "true")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let explicit_custom = explicit_detail.find("value=\"41\"").unwrap();
    let explicit_release = explicit_detail.find("value=\"42\"").unwrap();
    assert!(
        !explicit_detail[explicit_release..explicit_custom].contains("checked"),
        "explicit watchlist context overrides default recency selection"
    );
    assert!(explicit_detail[explicit_custom..].contains("data-anticipated"));
    assert!(explicit_detail[explicit_custom..].contains("checked"));

    let (status, _, filtered) = send(
        &harness.app,
        "GET",
        "/search/watchlists?q=caf%C3%A9&watchlistId=41",
        &[("hx-request", "true")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(filtered.contains("Café"));
    assert!(filtered.contains("value=\"41\""));
    assert!(filtered.contains("checked"));
    assert!(!filtered.contains("value=\"42\""));

    let (status, _, custom_scope) = send(
        &harness.app,
        "GET",
        "/search/watchlists?scope=custom&q=caf%C3%A9&watchlistId=41&anticipatedId=41",
        &[("hx-request", "true")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(custom_scope.contains("id=\"custom-watchlist-options\""));
    assert!(custom_scope.contains("data-anticipated"));

    let (status, _, none_found) = send(
        &harness.app,
        "GET",
        "/search/watchlists?q=nomatch",
        &[("hx-request", "true")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(none_found.contains("No watchlists match."));

    harness
        .database
        .execute_unprepared("DELETE FROM watchlists WHERE id = 41")
        .await
        .unwrap();
    let (status, _, single_detail) = send(
        &harness.app,
        "GET",
        "/search/detail?provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club&year=1999",
        &[("hx-request", "true")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(single_detail.contains("search-add-single"));
    assert!(!single_detail.contains("search-watchlist-picker"));
    assert!(single_detail.contains("value=\"42\""));
    assert!(single_detail.contains("checked"));
    assert_eq!(harness.transport.calls().len(), 0);
}

#[tokio::test]
async fn search_web_contextual_watchlist_enables_quick_add_and_preserves_context() {
    let harness = Harness::new(vec![
        FixtureRoute {
            path_contains: "/search/movie".into(),
            body: FixtureBody::Json(fight_club()),
        },
        FixtureRoute {
            path_contains: "/movie/550".into(),
            body: FixtureBody::Json(movie("Canonical Movie Title")),
        },
    ])
    .await;

    let (status, _, page) = send(
        &harness.app,
        "GET",
        "/search?query=fight%20club&type=movie&watchlist=41",
        &[],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("id=\"search-context\""));
    assert!(page.contains("href=\"/watchlists/41\""));
    assert!(page.contains(
        "id=\"search-active-watchlist\" type=\"hidden\" name=\"watchlist\" value=\"41\""
    ));
    assert!(page.contains(
        "id=\"search-quick-watchlist-id\" type=\"hidden\" name=\"watchlistId\" value=\"41\""
    ));
    assert!(page.contains("&amp;watchlist=41") || page.contains("&watchlist=41"));
    assert!(page.contains("class=\"search-quick-add\""));
    assert!(page.contains("name=\"quickAdd\" value=\"true\""));
    assert!(page.contains("hx-get=\"/search?query=fight%20club&amp;type=movie&amp;page=2\""));
    assert!(page.contains("hx-include=\"#search-active-watchlist\""));
    assert!(
        !page.contains("command=\"show-modal\"\n          hx-get=\"/search/detail\""),
        "search hit cards must not open #search-dialog before /search/detail swaps"
    );

    let (status, _, empty_contextual) = send(
        &harness.app,
        "GET",
        "/search?type=book&watchlist=41",
        &[],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(empty_contextual.contains("hx-get=\"/search/custom?query=&amp;type=book\""));
    assert!(empty_contextual.contains("hx-include=\"#search-preferred-watchlist\""));
    assert!(empty_contextual.contains("id=\"search-preferred-watchlist\""));

    let (status, headers, quick_ok) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("hx-request", "true"),
        ],
        "watchlistId=41&provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club&insertionPosition=end&quickAdd=true",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["hx-reswap"], "none");
    assert!(quick_ok.contains("Added to watchlist"));

    let (status, headers, quick_err) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("hx-request", "true"),
        ],
        "watchlistId=999&provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club&insertionPosition=end&quickAdd=true",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["hx-reswap"], "none");
    assert!(quick_err.contains("Watchlist not found."));

    let (status, _, detail_page) = send(&harness.app, "GET", "/watchlists/41", &[], "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(detail_page.contains("href=\"/search?watchlist=41\""));

    let (status, _, empty_list) = send(&harness.app, "GET", "/watchlists/42", &[], "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(empty_list.contains("href=\"/search?watchlist=42\""));
    assert!(empty_list.contains("This watchlist has no items yet."));
}

#[tokio::test]
async fn search_web_add_json_missing_watchlist() {
    let harness = Harness::new(vec![]).await;

    let (status, _, missing) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[
            ("content-type", "application/json"),
            ("accept", "application/json"),
        ],
        &json!({
            "watchlistId": 999,
            "provider": "tmdb",
            "providerId": "550",
            "mediaType": "movie",
            "title": "Fight Club"
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let missing_body: Value = serde_json::from_str(&missing).unwrap();
    assert_eq!(missing_body["code"], json!("not_found"));
    assert_eq!(missing_body["message"], json!("Watchlist not found."));
    assert_eq!(harness.transport.calls().len(), 0);
}

#[tokio::test]
async fn search_web_add_htmx_insertion_choice() {
    let harness = Harness::new(vec![]).await;

    let (status, _, choice) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("hx-request", "true"),
        ],
        "watchlistId=41&provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(choice.contains("Choose where to insert this item in the custom order."));
    assert!(choice.contains("id=\"search-add-alert\""));
    assert_eq!(harness.transport.calls().len(), 0);
}

#[tokio::test]
async fn search_web_add_htmx_success_and_db_row() {
    let harness = Harness::new(vec![FixtureRoute {
        path_contains: "/movie/550".into(),
        body: FixtureBody::Json(movie("Canonical Movie Title")),
    }])
    .await;

    let (status, headers, body) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("hx-request", "true"),
        ],
        "watchlistId=42&provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["hx-reswap"], "none");
    assert!(body.contains("Added to watchlist"));
    assert!(body.contains("hx-swap-oob=\"outerHTML\""));
    let trigger = headers["hx-trigger"].to_str().unwrap();
    assert!(trigger.contains("search-added"));
    assert!(trigger.contains("Added to watchlist"));
    assert_eq!(harness.transport.calls().len(), 1);
    assert!(harness.transport.calls()[0].url.contains("/movie/550"));

    let rows = query(
        &harness.database,
        "SELECT title, poster_path, is_watched, media_type FROM watchlist_items \
         WHERE watchlist_id = 42 AND tmdb_id = '550'",
    )
    .await;
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].try_get::<String>("", "title").unwrap(),
        "Canonical Movie Title"
    );
    assert_eq!(
        rows[0].try_get::<Option<i64>>("", "is_watched").unwrap(),
        Some(0)
    );
}

#[tokio::test]
async fn search_web_add_json_duplicate_no_refetch() {
    let harness = Harness::new(vec![FixtureRoute {
        path_contains: "/movie/550".into(),
        body: FixtureBody::Json(movie("Canonical Movie Title")),
    }])
    .await;

    let (status, _, _) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("hx-request", "true"),
        ],
        "watchlistId=42&provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(harness.transport.calls().len(), 1);

    let (status, _, duplicate) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[
            ("content-type", "application/json"),
            ("accept", "application/json"),
        ],
        &json!({
            "watchlistId": 42,
            "provider": "tmdb",
            "providerId": "550",
            "mediaType": "movie"
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let duplicate_body: Value = serde_json::from_str(&duplicate).unwrap();
    assert_eq!(
        duplicate_body,
        json!({
            "success": true,
            "code": "duplicate",
            "message": "Already in watchlist",
            "affectedCount": 0
        })
    );
    assert_eq!(harness.transport.calls().len(), 1);
}

#[tokio::test]
async fn search_web_add_json_provider_unavailable_no_row() {
    let harness = Harness::new(vec![FixtureRoute {
        path_contains: "/movie/552".into(),
        body: FixtureBody::Json(json!({"invalid": true})),
    }])
    .await;

    let (status, _, unavailable) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[
            ("content-type", "application/json"),
            ("accept", "application/json"),
        ],
        &json!({
            "watchlistId": 42,
            "provider": "tmdb",
            "providerId": "552",
            "mediaType": "movie"
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let unavailable_body: Value = serde_json::from_str(&unavailable).unwrap();
    assert_eq!(unavailable_body["code"], json!("provider_unavailable"));
    let leftover = query(
        &harness.database,
        "SELECT count(*) AS total FROM watchlist_items WHERE tmdb_id = '552'",
    )
    .await;
    assert_eq!(leftover[0].try_get::<i64>("", "total").unwrap(), 0);
}

#[tokio::test]
async fn search_web_custom_item_entry_points_and_validation() {
    let harness = Harness::new(vec![FixtureRoute {
        path_contains: "/search/movie".into(),
        body: FixtureBody::Json(json!({
            "page": 1,
            "total_pages": 1,
            "total_results": 1,
            "results": [{
                "id": 550,
                "title": "Fight Club",
                "poster_path": "/fight-club.jpg",
                "release_date": "1999-10-15",
                "vote_average": 8.4
            }]
        })),
    }])
    .await;

    let (status, _, empty_page) = send(&harness.app, "GET", "/search", &[], "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(empty_page.contains("Create Custom Item"));
    assert!(empty_page.contains("id=\"custom-item-dialog\""));

    let (status, _, final_results) = send(
        &harness.app,
        "GET",
        "/search?query=fight&type=movie&page=1",
        &[("hx-request", "true"), ("hx-target", "search-results")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(final_results.contains("id=\"search-end\""));
    assert!(final_results.contains("Can't find what you're looking for?"));
    assert!(final_results.contains("Create Custom Item"));

    let (status, _, prefilled_custom) = send(
        &harness.app,
        "GET",
        "/search/custom?query=Local%20Film&type=book&watchlist=41",
        &[("hx-request", "true")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(prefilled_custom.contains("value=\"Local Film\""));
    assert!(prefilled_custom.contains("value=\"book\" selected"));
    assert!(prefilled_custom.contains("value=\"41\""));
    assert!(prefilled_custom.contains("data-anticipated"));
    assert!(prefilled_custom.contains("checked"));
    let marker = "name=\"providerId\" value=\"";
    let start = prefilled_custom.find(marker).unwrap() + marker.len();
    let end = prefilled_custom[start..].find('"').unwrap() + start;
    let draft_id = &prefilled_custom[start..end];
    assert!(draft_id.starts_with("custom-"));

    let (status, _, bad_title) = send(
        &harness.app,
        "POST",
        "/search/custom",
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("hx-request", "true"),
        ],
        &format!(
            "providerId={draft_id}&title=%20%20&mediaType=book&year=2026&overview=Draft&watchlistId=41"
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(bad_title.contains("Title is required."));
    assert!(bad_title.contains("Draft"));
    assert!(bad_title.contains(&format!("name=\"providerId\" value=\"{draft_id}\"")));

    let (status, _, bad_date) = send(
        &harness.app,
        "POST",
        "/search/custom",
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("hx-request", "true"),
        ],
        &format!(
            "providerId={draft_id}&title=Valid&mediaType=movie&year=2026-02-30&watchlistId=41"
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(bad_date.contains("Release date must be a valid calendar date."));
    assert!(bad_date.contains("value=\"Valid\""));
    assert!(bad_date.contains(&format!("name=\"providerId\" value=\"{draft_id}\"")));
}

#[tokio::test]
async fn search_web_custom_item_single_step_add_and_json_compat() {
    let harness = Harness::new(vec![]).await;

    let (status, _, form_html) = send(
        &harness.app,
        "GET",
        "/search/custom?query=Local%20Screening&type=book&watchlist=41",
        &[("hx-request", "true")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let marker = "name=\"providerId\" value=\"";
    let start = form_html.find(marker).unwrap() + marker.len();
    let end = form_html[start..].find('"').unwrap() + start;
    let retry_id = &form_html[start..end];
    assert!(retry_id.starts_with("custom-"));

    let submit_body = format!(
        "providerId={retry_id}&title=Local%20Screening&mediaType=book&year=2026-05-14&overview=Hand%20picked&watchlistId=41&insertionPosition=beginning"
    );
    let (status, headers, notice_html) = send(
        &harness.app,
        "POST",
        "/search/custom",
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("hx-request", "true"),
        ],
        &submit_body,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["hx-reswap"], "none");
    let trigger = headers["hx-trigger"].to_str().unwrap();
    assert!(trigger.contains("custom-item-created"));
    assert!(trigger.contains("#custom-item-dialog"));
    assert!(trigger.contains("Added to watchlist"));
    assert!(notice_html.contains("Added to watchlist"));

    // Simulating a lost response and user retry with the same rendered form must deduplicate.
    let (status, headers, retry_html) = send(
        &harness.app,
        "POST",
        "/search/custom",
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("hx-request", "true"),
        ],
        &submit_body,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["hx-reswap"], "none");
    assert!(retry_html.contains("Already in watchlist"));
    let count = query(
        &harness.database,
        "SELECT count(*) AS total FROM watchlist_items WHERE watchlist_id = 41 AND title = 'Local Screening'",
    )
    .await;
    assert_eq!(count[0].try_get::<i64>("", "total").unwrap(), 1);

    let (status, _, draft_json) = send(
        &harness.app,
        "POST",
        "/search/custom",
        &[
            ("content-type", "application/json"),
            ("accept", "application/json"),
        ],
        &json!({
            "title": "JSON Draft Item",
            "mediaType": "book",
            "year": "2026-05-14",
            "overview": "Draft"
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let draft: Value = serde_json::from_str(&draft_json).unwrap();
    assert_eq!(draft["provider"], json!("custom"));
    let custom_id = draft["providerId"].as_str().unwrap();
    assert!(custom_id.starts_with("custom-"));

    let form_body = format!(
        "watchlistId=41&provider=custom&providerId={custom_id}&mediaType=book&title=JSON%20Draft%20Item&releaseDate=2026-05-14&insertionPosition=beginning"
    );
    let (status, headers, _) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("hx-request", "true"),
        ],
        &form_body,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers["hx-trigger"]
            .to_str()
            .unwrap()
            .contains("Added to watchlist")
    );

    let (status, _, duplicate_json) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[
            ("content-type", "application/json"),
            ("accept", "application/json"),
        ],
        &json!({
            "watchlistId": 41,
            "provider": "custom",
            "providerId": custom_id,
            "mediaType": "book",
            "title": "JSON Draft Item",
            "releaseDate": "2026-05-14",
            "insertionPosition": "beginning"
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let duplicate: Value = serde_json::from_str(&duplicate_json).unwrap();
    assert_eq!(duplicate["code"], json!("duplicate"));
    assert_eq!(duplicate["affectedCount"], json!(0));

    let (status, _, tv_alert) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("hx-request", "true"),
        ],
        "watchlistId=42&provider=custom&providerId=custom-tv&mediaType=tv&title=Local%20Show",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        tv_alert.contains("TV shows must come from TMDB so Janus can expand them into episodes.")
    );

    let (status, _, watchlist_page) = send(&harness.app, "GET", "/watchlists/41", &[], "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(watchlist_page.contains("Local Screening"));
    assert!(watchlist_page.contains("JSON Draft Item"));
    assert!(watchlist_page.contains("2026"));
}

#[tokio::test]
async fn search_web_add_missing_anchor_keeps_invalid_reference_response() {
    let harness = Harness::new(vec![]).await;
    let (status, _, body) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[
            ("content-type", "application/json"),
            ("accept", "application/json"),
        ],
        &json!({
            "watchlistId": 41,
            "provider": "tmdb",
            "providerId": "550",
            "mediaType": "movie",
            "insertionPosition": "before"
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let response: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(response["code"], "invalid_reference");
    assert_eq!(
        response["message"],
        "Reference item is required for anchored insertion."
    );
    assert!(harness.transport.calls().is_empty());
}

#[tokio::test]
async fn search_web_detail_opens_after_swap_and_add_syncs_preferred_and_scoped_context() {
    let harness = Harness::new(vec![FixtureRoute {
        path_contains: "/movie/550".into(),
        body: FixtureBody::Json(movie("Fight Club")),
    }])
    .await;

    let (status, detail_headers, detail_body) = send(
        &harness.app,
        "GET",
        "/search/detail?provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club",
        &[("hx-request", "true")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        detail_headers["hx-trigger-after-swap"],
        "{\"dialog-open\":\"#search-dialog\"}"
    );
    assert!(detail_body.contains("data-search-target-name"));

    let (status, headers, body) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("hx-request", "true"),
            (
                "hx-current-url",
                "http://127.0.0.1/search?query=fight+club&type=movie&page=1&watchlist=42",
            ),
        ],
        "watchlistId=41&provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club&insertionPosition=end",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers["hx-replace-url"],
        "/search?query=fight+club&type=movie&page=1&watchlist=41"
    );
    assert!(body.contains("id=\"search-preferred-watchlist\""));
    assert!(body.contains("value=\"41\""));
    assert!(body.contains("id=\"search-context\""));
    assert!(body.contains("href=\"/watchlists/41\""));
    assert!(body.contains("id=\"search-active-watchlist\""));
    assert!(body.contains("id=\"search-quick-watchlist-id\""));

    let (status, dup_headers, dup_body) = send(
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
    assert_eq!(status, StatusCode::OK);
    assert!(dup_headers.get("hx-replace-url").is_none());
    assert!(dup_body.contains("Already in watchlist"));
    assert!(dup_body.contains("id=\"search-preferred-watchlist\""));
    assert!(!dup_body.contains("id=\"search-context\""));
}

#[tokio::test]
async fn search_web_stamp_last_added_beats_same_second_and_iso_timestamps() {
    let harness = Harness::new(vec![FixtureRoute {
        path_contains: "/movie/550".into(),
        body: FixtureBody::Json(movie("Fight Club")),
    }])
    .await;
    harness
        .database
        .execute_unprepared(
            "UPDATE watchlists SET created_at = '2026-12-16T00:00:00Z', last_item_added_at = '2026-12-16T00:00:00Z' WHERE id = 42",
        )
        .await
        .unwrap();

    let (status, _, _) = send(
        &harness.app,
        "POST",
        "/search/add",
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("hx-request", "true"),
        ],
        "watchlistId=41&provider=tmdb&providerId=550&mediaType=movie&title=Fight%20Club&insertionPosition=end",
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, detail) = send(
        &harness.app,
        "GET",
        "/search/detail?provider=tmdb&providerId=603&mediaType=movie&title=The%20Matrix",
        &[("hx-request", "true")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let summary_end = detail.find("id=\"search-watchlist-options\"").unwrap();
    assert!(detail[..summary_end].contains("Café"));
}
