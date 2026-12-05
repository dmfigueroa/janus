//! Public web and MCP behavior for RAWG games and Google Books additions.
//!
//! Every provider call is fixture-backed; no live provider is contacted.

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use janus_v2::integrations::Providers;
use janus_v2::integrations::comicvine::ComicvineClient;
use janus_v2::integrations::google_books::{
    FixtureRoute as BookRoute, FixtureTransport as BookTransport, GoogleBooksClient,
};
use janus_v2::integrations::rawg::{
    FixtureRoute as GameRoute, FixtureTransport as GameTransport, RawgClient,
};
use janus_v2::integrations::tmdb::{FixtureTransport as TmdbTransport, TmdbClient};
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
            "janus-v2-providers-{}-{}.db",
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
    app: axum::Router,
    session: String,
    games: GameTransport,
    books: BookTransport,
    _fixture: Fixture,
}

impl Harness {
    async fn new(games: Vec<GameRoute>, books: Vec<BookRoute>) -> Self {
        let fixture = Fixture::v1();
        let database = janus_v2::open_database(&fixture.0).await.unwrap();
        let games = GameTransport::new(games);
        let books = BookTransport::new(books);
        let providers = Providers::new(
            Arc::new(TmdbClient::with_key(
                TmdbTransport::new(vec![]),
                Some("tmdb-key".into()),
            )),
            Arc::new(RawgClient::with_key(games.clone(), Some("rawg-key".into()))),
            Arc::new(GoogleBooksClient::with_key(
                books.clone(),
                Some("books-key".into()),
            )),
            Arc::new(ComicvineClient::with_key(
                janus_v2::integrations::comicvine::LiveTransport::query("api_key"),
                None,
            )),
        );
        let app = janus_v2::database_router_with_providers(database.clone(), providers);
        let session = init_session(&app).await;
        Self {
            database,
            app,
            session,
            games,
            books,
            _fixture: fixture,
        }
    }
}

async fn init_session(app: &axum::Router) -> String {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/mcp")
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .header("host", "localhost:3001")
                .body(Body::from(
                    json!({
                        "jsonrpc": "2.0",
                        "id": 1,
                        "method": "initialize",
                        "params": {
                            "protocolVersion": "2025-03-26",
                            "capabilities": {},
                            "clientInfo": {"name": "janus-test", "version": "0"}
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let session = response
        .headers()
        .get("mcp-session-id")
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let _ = response.into_body().collect().await.unwrap();
    let notified = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/mcp")
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .header("host", "localhost:3001")
                .header("mcp-session-id", &session)
                .body(Body::from(
                    json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let _ = notified.into_body().collect().await.unwrap();
    session
}

async fn tool_call(app: &axum::Router, session: &str, name: &str, arguments: Value) -> Value {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/mcp")
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .header("host", "localhost:3001")
                .header("mcp-session-id", session)
                .body(Body::from(
                    json!({
                        "jsonrpc": "2.0",
                        "id": 9,
                        "method": "tools/call",
                        "params": {"name": name, "arguments": arguments}
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let payload: Value = serde_json::from_slice(&bytes).unwrap();
    assert_ne!(payload["result"]["isError"], json!(true), "{payload}");
    serde_json::from_str(payload["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

async fn web(
    app: &axum::Router,
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (StatusCode, String) {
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
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

async fn row(database: &DatabaseConnection, tmdb_id: &str) -> sea_orm::QueryResult {
    database
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT source, media_type, title, poster_path, release_date, vote_average, runtime, authors \
             FROM watchlist_items WHERE watchlist_id = 42 AND tmdb_id = ?",
            vec![tmdb_id.to_owned().into()],
        ))
        .await
        .unwrap()
        .unwrap()
}

fn game_search() -> Value {
    json!({
        "count": 41,
        "results": [{
            "id": 3498,
            "name": "Hades",
            "background_image": "https://media.rawg.io/hades.jpg",
            "released": "2020-09-17",
            "rating": 4.4
        }]
    })
}

fn game_details() -> Value {
    json!({
        "id": 3498,
        "name": "Canonical Hades",
        "background_image": "/hades.jpg",
        "released": "2020-09-17",
        "rating": 4.4
    })
}

fn book_search() -> Value {
    json!({
        "totalItems": 41,
        "items": [{
            "id": "book-42",
            "volumeInfo": {
                "title": "Canonical Book",
                "authors": ["Author One", "Author Two"],
                "publishedDate": "2024-02-03",
                "averageRating": 4.5,
                "imageLinks": {"thumbnail": "http://example.com/cover.jpg&zoom=1&edge=curl"}
            }
        }]
    })
}

fn book_details() -> Value {
    json!({
        "id": "book-42",
        "volumeInfo": {
            "title": "Canonical Book",
            "authors": ["Author One", "Author Two"],
            "publishedDate": "2024-02-03",
            "averageRating": 4.5,
            "imageLinks": {"thumbnail": "http://example.com/cover.jpg&zoom=1&edge=curl"}
        }
    })
}

fn games(routes: Vec<GameRoute>) -> Vec<GameRoute> {
    routes
}

#[tokio::test]
async fn mcp_search_game_reports_provider_fields_and_pages() {
    let harness = Harness::new(
        games(vec![GameRoute {
            path_contains: "/api/games?search=".into(),
            body: janus_v2::integrations::provider::FixtureBody::Json(game_search()),
        }]),
        vec![],
    )
    .await;
    let found = tool_call(
        &harness.app,
        &harness.session,
        "search_media",
        json!({"query": "Hades", "mediaType": "game", "page": 1}),
    )
    .await;
    assert_eq!(found["success"], true);
    assert_eq!(found["totalResults"], 41);
    assert_eq!(found["totalPages"], 3);
    let hit = &found["results"][0];
    assert_eq!(hit["provider"], "rawg");
    assert_eq!(hit["providerId"], "3498");
    assert_eq!(hit["mediaType"], "game");
    assert_eq!(hit["title"], "Hades");
    assert_eq!(hit["year"], "2020");
}

#[tokio::test]
async fn web_search_shows_authors_only_for_books() {
    let harness = Harness::new(
        games(vec![GameRoute {
            path_contains: "/api/games?search=".into(),
            body: janus_v2::integrations::provider::FixtureBody::Json(game_search()),
        }]),
        vec![BookRoute {
            path_contains: "/books/v1/volumes?q=".into(),
            body: janus_v2::integrations::provider::FixtureBody::Json(book_search()),
        }],
    )
    .await;

    let (status, book) = web(
        &harness.app,
        "GET",
        "/v2/search?query=Dune&type=book",
        &[("hx-request", "true")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(book.contains("class=\"search-authors\""));
    assert!(book.contains("Author One, Author Two"));

    let (status, game) = web(
        &harness.app,
        "GET",
        "/v2/search?query=Hades&type=game",
        &[("hx-request", "true")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!game.contains("search-authors"));
}

#[tokio::test]
async fn mcp_add_game_persists_canonical_metadata_then_duplicates() {
    let harness = Harness::new(
        games(vec![GameRoute {
            path_contains: "/api/games/3498".into(),
            body: janus_v2::integrations::provider::FixtureBody::Json(game_details()),
        }]),
        vec![],
    )
    .await;
    let additions = json!({"additions": [
        {"watchlistId": 42, "provider": "rawg", "providerId": "3498", "mediaType": "game"}
    ]});
    let added = tool_call(
        &harness.app,
        &harness.session,
        "add_media_to_watchlists",
        additions.clone(),
    )
    .await;
    assert_eq!(added["results"][0]["code"], "added");
    assert_eq!(added["results"][0]["affectedCount"], 1);

    let stored = row(&harness.database, "3498").await;
    assert_eq!(stored.try_get::<String>("", "source").unwrap(), "rawg");
    assert_eq!(stored.try_get::<String>("", "media_type").unwrap(), "game");
    assert_eq!(
        stored.try_get::<String>("", "title").unwrap(),
        "Canonical Hades"
    );
    assert_eq!(
        stored.try_get::<Option<String>>("", "poster_path").unwrap(),
        Some("/hades.jpg".to_owned())
    );
    assert_eq!(
        stored
            .try_get::<Option<String>>("", "release_date")
            .unwrap(),
        Some("2020-09-17".to_owned())
    );
    assert!((stored.try_get::<f64>("", "vote_average").unwrap() - 8.8).abs() < 1e-9);
    assert_eq!(stored.try_get::<i64>("", "runtime").unwrap(), 0);
    assert_eq!(
        stored.try_get::<Option<String>>("", "authors").unwrap(),
        None
    );

    let duplicate = tool_call(
        &harness.app,
        &harness.session,
        "add_media_to_watchlists",
        additions,
    )
    .await;
    assert_eq!(duplicate["results"][0]["code"], "duplicate");
    assert_eq!(duplicate["results"][0]["message"], "Already in watchlist");
    assert_eq!(harness.games.calls().len(), 1);
}

#[tokio::test]
async fn mcp_add_book_persists_authors_json() {
    let harness = Harness::new(
        vec![],
        vec![BookRoute {
            path_contains: "/books/v1/volumes/book-42".into(),
            body: janus_v2::integrations::provider::FixtureBody::Json(book_details()),
        }],
    )
    .await;
    let added = tool_call(
        &harness.app,
        &harness.session,
        "add_media_to_watchlists",
        json!({"additions": [
            {"watchlistId": 42, "provider": "google_books", "providerId": "book-42", "mediaType": "book"}
        ]}),
    )
    .await;
    assert_eq!(added["results"][0]["code"], "added");

    let stored = row(&harness.database, "book-42").await;
    assert_eq!(
        stored.try_get::<String>("", "source").unwrap(),
        "google_books"
    );
    assert_eq!(stored.try_get::<String>("", "media_type").unwrap(), "book");
    assert_eq!(
        stored.try_get::<String>("", "title").unwrap(),
        "Canonical Book"
    );
    assert_eq!(
        stored.try_get::<Option<String>>("", "poster_path").unwrap(),
        Some("https://example.com/cover.jpg&zoom=0".to_owned())
    );
    assert_eq!(
        stored.try_get::<String>("", "authors").unwrap(),
        r#"["Author One","Author Two"]"#
    );
    assert_eq!(harness.books.calls().len(), 1);
}

#[tokio::test]
async fn web_add_game_reports_durable_row() {
    let harness = Harness::new(
        games(vec![GameRoute {
            path_contains: "/api/games/3498".into(),
            body: janus_v2::integrations::provider::FixtureBody::Json(game_details()),
        }]),
        vec![],
    )
    .await;
    let (status, body) = web(
        &harness.app,
        "POST",
        "/v2/search/add",
        &[
            ("content-type", "application/json"),
            ("accept", "application/json"),
        ],
        &json!({
            "watchlistId": 42,
            "provider": "rawg",
            "providerId": "3498",
            "mediaType": "game"
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["code"], "added");
    assert_eq!(
        row(&harness.database, "3498")
            .await
            .try_get::<String>("", "source")
            .unwrap(),
        "rawg"
    );
}

#[tokio::test]
async fn configured_outage_and_missing_key_use_distinct_codes() {
    let outage = Harness::new(
        games(vec![GameRoute {
            path_contains: "/api/games/3498".into(),
            body: janus_v2::integrations::provider::FixtureBody::Unavailable,
        }]),
        vec![],
    )
    .await;
    let unavailable = tool_call(
        &outage.app,
        &outage.session,
        "add_media_to_watchlists",
        json!({"additions": [
            {"watchlistId": 42, "provider": "rawg", "providerId": "3498", "mediaType": "game"}
        ]}),
    )
    .await;
    assert_eq!(unavailable["results"][0]["code"], "provider_unavailable");
    assert_eq!(
        unavailable["results"][0]["message"],
        "RAWG is temporarily unavailable. Please try again later."
    );

    let fixture = Fixture::v1();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let providers = Providers::tmdb_only(Arc::new(TmdbClient::with_key(
        TmdbTransport::new(vec![]),
        Some("tmdb-key".into()),
    )));
    let app = janus_v2::database_router_with_providers(database, providers);
    let session = init_session(&app).await;
    let not_configured = tool_call(
        &app,
        &session,
        "add_media_to_watchlists",
        json!({"additions": [
            {"watchlistId": 42, "provider": "rawg", "providerId": "3498", "mediaType": "game"}
        ]}),
    )
    .await;
    assert_eq!(
        not_configured["results"][0]["code"],
        "provider_not_configured"
    );
}

#[tokio::test]
async fn batch_continues_after_a_provider_failure() {
    let harness = Harness::new(
        vec![],
        vec![BookRoute {
            path_contains: "/books/v1/volumes/book-42".into(),
            body: janus_v2::integrations::provider::FixtureBody::Json(book_details()),
        }],
    )
    .await;
    let batch = tool_call(
        &harness.app,
        &harness.session,
        "add_media_to_watchlists",
        json!({"additions": [
            {"watchlistId": 42, "provider": "rawg", "providerId": "3498", "mediaType": "game"},
            {"watchlistId": 42, "provider": "google_books", "providerId": "book-42", "mediaType": "book"}
        ]}),
    )
    .await;
    assert_eq!(batch["results"][0]["index"], 0);
    assert_eq!(batch["results"][0]["code"], "provider_unavailable");
    assert_eq!(batch["results"][1]["index"], 1);
    assert_eq!(batch["results"][1]["code"], "added");
    assert_eq!(batch["results"][1]["affectedCount"], 1);
}

#[tokio::test]
async fn invalid_game_id_is_a_boundary_validation_error() {
    let harness = Harness::new(vec![], vec![]).await;
    let result = tool_call(
        &harness.app,
        &harness.session,
        "add_media_to_watchlists",
        json!({"additions": [
            {"watchlistId": 42, "provider": "rawg", "providerId": "1?key=x", "mediaType": "game"}
        ]}),
    )
    .await;
    assert_eq!(result["results"][0]["code"], "validation_error");
    assert_eq!(
        result["results"][0]["message"],
        "Provider ID must be a positive decimal integer."
    );
    assert!(harness.games.calls().is_empty());
}
