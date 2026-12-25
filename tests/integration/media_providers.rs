use crate::common::seeded_memory_db;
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
use janus_v2::integrations::rawg::{FixtureRoute as GameRoute, FixtureTransport as GameTransport, RawgClient};
use janus_v2::integrations::tmdb::{FixtureTransport as TmdbTransport, TmdbClient};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

struct Harness {
    database: DatabaseConnection,
    app: axum::Router,
    session: String,
    games: GameTransport,
    books: BookTransport,
}

impl Harness {
    async fn new(games: Vec<GameRoute>, books: Vec<BookRoute>) -> Self {
        let database = seeded_memory_db().await;
        let games = GameTransport::new(games);
        let books = BookTransport::new(books);
        let providers = Providers::new(
            Arc::new(TmdbClient::with_key(TmdbTransport::new(vec![]), Some("tmdb-key".into()))),
            Arc::new(RawgClient::with_key(games.clone(), Some("rawg-key".into()))),
            Arc::new(GoogleBooksClient::with_key(books.clone(), Some("books-key".into()))),
            Arc::new(ComicvineClient::with_key(
                janus_v2::integrations::comicvine::LiveTransport::query("api_key"),
                None,
            )),
        );
        let app = janus_v2::database_router_with_providers(database.clone(), providers);
        let session = crate::common::mcp_session(&app, "media-providers-test").await;
        Self { database, app, session, games, books }
    }
}

async fn tool_call(app: &axum::Router, session: &str, name: &str, arguments: Value) -> Value {
    let response = crate::common::rpc(
        app,
        json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {"name": name, "arguments": arguments}}),
        Some(session),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let payload: Value = serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_ne!(payload["result"]["isError"], json!(true), "{payload}");
    serde_json::from_str(payload["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

async fn row(database: &DatabaseConnection, tmdb_id: &str) -> sea_orm::QueryResult {
    database
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT source, media_type, title, poster_path, release_date, vote_average, runtime, authors FROM watchlist_items WHERE watchlist_id = 42 AND tmdb_id = ?",
            vec![tmdb_id.to_owned().into()],
        ))
        .await
        .unwrap()
        .unwrap()
}

fn game_search() -> Value {
    json!({"count": 41, "results": [{"id": 3498, "name": "Hades", "background_image": "https://media.rawg.io/hades.jpg", "released": "2020-09-17", "rating": 4.4}]})
}

fn game_details() -> Value {
    json!({"id": 3498, "name": "Canonical Hades", "background_image": "/hades.jpg", "released": "2020-09-17", "rating": 4.4})
}

fn book_details() -> Value {
    json!({"id": "book-42", "volumeInfo": {"title": "Canonical Book", "authors": ["Author One", "Author Two"], "publishedDate": "2024-02-03", "averageRating": 4.5, "imageLinks": {"thumbnail": "http://example.com/cover.jpg&zoom=1&edge=curl"}}})
}

#[tokio::test]
async fn mcp_and_web_search_games_and_books() {
    let harness = Harness::new(
        vec![GameRoute {
            path_contains: "/api/games?search=".into(),
            body: janus_v2::integrations::provider::FixtureBody::Json(game_search()),
        }],
        vec![BookRoute {
            path_contains: "/books/v1/volumes?q=".into(),
            body: janus_v2::integrations::provider::FixtureBody::Json(
                json!({"totalItems": 41, "items": [book_details()]}),
            ),
        }],
    )
    .await;
    let found = tool_call(
        &harness.app,
        &harness.session,
        "search_media",
        json!({"query": "Hades", "mediaType": "game", "page": 1}),
    )
    .await;
    assert_eq!((found["success"].as_bool(), found["results"][0]["provider"].as_str()), (Some(true), Some("rawg")));

    let book_resp = harness
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/search?query=Dune&type=book")
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let book_html = String::from_utf8(book_resp.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(book_html.contains("class=\"search-authors\"") && book_html.contains("Author One, Author Two"));

    let game_resp = harness
        .app
        .oneshot(
            Request::builder()
                .uri("/search?query=Hades&type=game")
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let game_html = String::from_utf8(game_resp.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(!game_html.contains("search-authors"));
}

#[tokio::test]
async fn mcp_add_game_and_web_add_game_persist_and_deduplicate() {
    let harness = Harness::new(
        vec![GameRoute {
            path_contains: "/api/games/3498".into(),
            body: janus_v2::integrations::provider::FixtureBody::Json(game_details()),
        }],
        vec![],
    )
    .await;
    let additions =
        json!({"additions": [{"watchlistId": 42, "provider": "rawg", "providerId": "3498", "mediaType": "game"}]});
    let added = tool_call(&harness.app, &harness.session, "add_media_to_watchlists", additions.clone()).await;
    assert_eq!(added["results"][0]["code"], "added");
    let stored = row(&harness.database, "3498").await;
    assert_eq!(
        (
            stored.try_get::<String>("", "source").unwrap().as_str(),
            stored.try_get::<String>("", "title").unwrap().as_str()
        ),
        ("rawg", "Canonical Hades")
    );
    assert!((stored.try_get::<f64>("", "vote_average").unwrap() - 8.8).abs() < 1e-9);

    let duplicate = tool_call(&harness.app, &harness.session, "add_media_to_watchlists", additions).await;
    assert_eq!(duplicate["results"][0]["code"], "duplicate");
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
    let added = tool_call(&harness.app, &harness.session, "add_media_to_watchlists", json!({"additions": [{"watchlistId": 42, "provider": "google_books", "providerId": "book-42", "mediaType": "book"}]})).await;
    assert_eq!(added["results"][0]["code"], "added");
    let stored = row(&harness.database, "book-42").await;
    assert_eq!(stored.try_get::<String>("", "authors").unwrap(), r#"["Author One","Author Two"]"#);
    assert_eq!(
        stored.try_get::<Option<String>>("", "poster_path").unwrap(),
        Some("https://example.com/cover.jpg&zoom=0".to_owned())
    );
    assert_eq!(harness.books.calls().len(), 1);
}

#[tokio::test]
async fn configured_outage_and_missing_key_use_distinct_codes() {
    let outage = Harness::new(
        vec![GameRoute {
            path_contains: "/api/games/3498".into(),
            body: janus_v2::integrations::provider::FixtureBody::Unavailable,
        }],
        vec![],
    )
    .await;
    let unavailable = tool_call(
        &outage.app,
        &outage.session,
        "add_media_to_watchlists",
        json!({"additions": [{"watchlistId": 42, "provider": "rawg", "providerId": "3498", "mediaType": "game"}]}),
    )
    .await;
    assert_eq!(unavailable["results"][0]["code"], "provider_unavailable");

    let providers =
        Providers::tmdb_only(Arc::new(TmdbClient::with_key(TmdbTransport::new(vec![]), Some("tmdb-key".into()))));
    let app = janus_v2::database_router_with_providers(seeded_memory_db().await, providers);
    let session = crate::common::mcp_session(&app, "media-missing-key").await;
    let not_configured = tool_call(
        &app,
        &session,
        "add_media_to_watchlists",
        json!({"additions": [{"watchlistId": 42, "provider": "rawg", "providerId": "3498", "mediaType": "game"}]}),
    )
    .await;
    assert_eq!(not_configured["results"][0]["code"], "provider_not_configured");
}

#[tokio::test]
async fn batch_continues_after_provider_failure_and_rejects_invalid_game_id() {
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
            {"watchlistId": 42, "provider": "rawg", "providerId": "1?key=x", "mediaType": "game"},
            {"watchlistId": 42, "provider": "rawg", "providerId": "3498", "mediaType": "game"},
            {"watchlistId": 42, "provider": "google_books", "providerId": "book-42", "mediaType": "book"}
        ]}),
    )
    .await;
    assert_eq!(
        (
            batch["results"][0]["code"].as_str(),
            batch["results"][1]["code"].as_str(),
            batch["results"][2]["code"].as_str()
        ),
        (Some("validation_error"), Some("provider_unavailable"), Some("added"))
    );
}
