//! Fixture-backed ComicVine client and public search/add behavior.
//!
//! Provider HTTP never leaves the process, and the end-to-end additions run
//! against a disposable v1 SQLite fixture.

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use janus_v2::integrations::Providers;
use janus_v2::integrations::comicvine::{
    ComicvineCatalog, ComicvineClient, ComicvineFailure, FixtureBody, FixtureRoute,
    FixtureTransport, validate_id,
};
use janus_v2::integrations::google_books::{FixtureTransport as BookTransport, GoogleBooksClient};
use janus_v2::integrations::rawg::{FixtureTransport as GameTransport, RawgClient};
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

fn fixture_client(
    routes: Vec<FixtureRoute>,
) -> (ComicvineClient<FixtureTransport>, FixtureTransport) {
    let transport = FixtureTransport::new(routes);
    let client = ComicvineClient::with_key(transport.clone(), Some("test-comic-key".into()));
    (client, transport)
}

fn search_response() -> Value {
    json!({
        "error": "OK",
        "number_of_total_results": 41,
        "results": [{
            "id": 4050,
            "name": "Saga",
            "image": {
                "medium_url": "https://cdn.example/medium.jpg",
                "small_url": "https://cdn.example/small.jpg"
            },
            "start_year": "2012",
            "deck": "Deck text",
            "description": "Description text"
        }]
    })
}

fn issue_page(start: u64, count: u64, total: u32) -> Value {
    let results: Vec<Value> = (start..start + count)
        .map(|id| {
            json!({
                "id": id,
                "name": format!("Issue {id}"),
                "issue_number": id.to_string()
            })
        })
        .collect();
    json!({
        "error": "OK",
        "number_of_total_results": total,
        "results": results
    })
}

fn offset_of(url: &str) -> u32 {
    let tail = url.split("offset=").nth(1).expect("offset query parameter");
    let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().expect("numeric offset")
}

#[tokio::test]
async fn search_page_two_requests_limit_and_maps_the_hit() {
    let (client, transport) = fixture_client(vec![FixtureRoute {
        path_contains: "/api/search/".into(),
        body: FixtureBody::Json(search_response()),
    }]);
    let page = client.search("Saga Volume", 2).await.unwrap();
    assert_eq!(page.total_results, 41);
    let hit = &page.hits[0];
    assert_eq!(hit.id, "4050");
    assert_eq!(hit.title, "Saga");
    assert_eq!(
        hit.poster.as_deref(),
        Some("https://cdn.example/medium.jpg")
    );
    assert_eq!(hit.year.as_deref(), Some("2012"));
    assert_eq!(hit.overview.as_deref(), Some("Deck text"));

    let calls = transport.calls();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].url.contains("/api/search/?format=json"));
    assert!(calls[0].url.contains("resources=volume"));
    assert!(calls[0].url.contains("query=Saga%20Volume"));
    assert!(calls[0].url.contains("page=2"));
    assert!(calls[0].url.contains("limit=20"));
    assert_eq!(calls[0].api_key, "test-comic-key");
}

#[tokio::test]
async fn search_falls_back_for_missing_fields_and_rejects_provider_errors() {
    let (client, _) = fixture_client(vec![FixtureRoute {
        path_contains: "/api/search/".into(),
        body: FixtureBody::Json(json!({
            "error": "OK",
            "number_of_total_results": 1,
            "results": [{
                "id": 1,
                "name": null,
                "image": {"medium_url": "", "small_url": "https://cdn.example/small.jpg"},
                "start_year": "",
                "deck": "",
                "description": "Fallback overview"
            }]
        })),
    }]);
    let page = client.search("anything", 1).await.unwrap();
    let hit = &page.hits[0];
    assert_eq!(hit.title, "Unknown Title");
    assert_eq!(hit.poster.as_deref(), Some("https://cdn.example/small.jpg"));
    assert_eq!(hit.year, None);
    assert_eq!(hit.overview.as_deref(), Some("Fallback overview"));

    let (client, _) = fixture_client(vec![FixtureRoute {
        path_contains: "/api/search/".into(),
        body: FixtureBody::Json(json!({
            "error": "Invalid API Key",
            "number_of_total_results": 0,
            "results": []
        })),
    }]);
    assert_eq!(
        client.search("anything", 1).await.unwrap_err(),
        ComicvineFailure::Unavailable
    );

    let (client, _) = fixture_client(vec![FixtureRoute {
        path_contains: "/api/search/".into(),
        body: FixtureBody::Json(json!({"error": "OK", "results": "nope"})),
    }]);
    assert_eq!(
        client.search("anything", 1).await.unwrap_err(),
        ComicvineFailure::Unavailable
    );
}

#[tokio::test]
async fn volume_details_fall_back_to_unknown_title() {
    let (client, transport) = fixture_client(vec![FixtureRoute {
        path_contains: "/api/volume/".into(),
        body: FixtureBody::Json(json!({
            "error": "OK",
            "results": {"name": null}
        })),
    }]);
    let volume = client.volume("4050").await.unwrap();
    assert_eq!(volume.title, "Unknown Title");
    let calls = transport.calls();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].url.contains("/api/volume/4050-4050/?format=json"));
}

#[tokio::test]
async fn issue_pages_are_concatenated_in_offset_order() {
    let (client, transport) = fixture_client(vec![
        FixtureRoute {
            path_contains: "offset=300".into(),
            body: FixtureBody::Json(issue_page(300, 50, 350)),
        },
        FixtureRoute {
            path_contains: "offset=200".into(),
            body: FixtureBody::Json(issue_page(200, 100, 350)),
        },
        FixtureRoute {
            path_contains: "offset=100".into(),
            body: FixtureBody::Json(issue_page(100, 100, 350)),
        },
        FixtureRoute {
            path_contains: "offset=0".into(),
            body: FixtureBody::Json(issue_page(0, 100, 350)),
        },
    ]);
    let issues = client.issues("4050").await.unwrap();
    assert_eq!(issues.len(), 350);
    let ids: Vec<String> = issues.into_iter().map(|issue| issue.id).collect();
    let expected: Vec<String> = (0..350).map(|id| id.to_string()).collect();
    assert_eq!(ids, expected);

    let calls = transport.calls();
    assert_eq!(calls.len(), 4);
    let mut offsets: Vec<u32> = calls.iter().map(|call| offset_of(&call.url)).collect();
    offsets.sort_unstable();
    assert_eq!(offsets, [0, 100, 200, 300]);
    assert!(calls[0].url.contains("filter=volume:4050"));
    assert!(calls[0].url.contains("limit=100"));
    assert!(calls[0].url.contains("sort=issue_number:asc"));
}

#[tokio::test]
async fn issue_details_carry_the_parent_volume() {
    let (client, transport) = fixture_client(vec![FixtureRoute {
        path_contains: "/api/issue/".into(),
        body: FixtureBody::Json(json!({
            "error": "OK",
            "results": {
                "id": 9001,
                "name": "Issue One",
                "issue_number": "7",
                "image": {"medium_url": "https://cdn.example/issue.jpg"},
                "cover_date": "2012-03-14",
                "description": "Plot",
                "deck": "Deck",
                "volume": {"id": 4050, "name": "Canonical Volume"}
            }
        })),
    }]);
    let detail = client.issue("9001").await.unwrap();
    assert_eq!(detail.issue.id, "9001");
    assert_eq!(detail.issue.title, "Issue One");
    assert_eq!(detail.issue.issue_number.as_deref(), Some("7"));
    assert_eq!(detail.issue.cover_date.as_deref(), Some("2012-03-14"));
    assert_eq!(
        detail.issue.poster.as_deref(),
        Some("https://cdn.example/issue.jpg")
    );
    assert_eq!(detail.parent_id, "4050");
    assert_eq!(detail.parent_title.as_deref(), Some("Canonical Volume"));
    assert!(
        transport.calls()[0]
            .url
            .contains("/api/issue/4000-9001/?format=json")
    );
}

#[tokio::test]
async fn missing_key_is_not_configured_without_a_call() {
    let transport = FixtureTransport::new(vec![FixtureRoute {
        path_contains: "/api/issue/".into(),
        body: FixtureBody::Json(json!({"error": "OK", "results": {}})),
    }]);
    let client = ComicvineClient::with_key(transport.clone(), None);
    assert_eq!(
        client.issue("9001").await.unwrap_err(),
        ComicvineFailure::NotConfigured
    );
    assert!(transport.calls().is_empty());
}

#[tokio::test]
async fn adversarial_ids_are_rejected_before_a_call() {
    let (client, transport) = fixture_client(vec![]);
    for id in ["..", "0", "01", "123,name:bar", "has space"] {
        assert_eq!(
            client.issue(id).await.unwrap_err(),
            ComicvineFailure::Unavailable,
            "issue {id}"
        );
        assert_eq!(
            client.volume(id).await.unwrap_err(),
            ComicvineFailure::Unavailable,
            "volume {id}"
        );
        assert_eq!(
            client.issues(id).await.unwrap_err(),
            ComicvineFailure::Unavailable,
            "issues {id}"
        );
    }
    assert!(transport.calls().is_empty());
}

#[test]
fn boundary_messages_name_the_problem() {
    assert_eq!(validate_id(""), Err("Provider ID is required."));
    assert_eq!(validate_id("  "), Err("Provider ID is required."));
    assert_eq!(
        validate_id("12a"),
        Err("Provider ID must be a positive decimal integer.")
    );
    assert_eq!(
        validate_id("0"),
        Err("Provider ID must be a positive decimal integer.")
    );
    assert_eq!(
        validate_id("9007199254740992"),
        Err("Provider ID must be a positive decimal integer.")
    );
    assert_eq!(validate_id("4050"), Ok("4050"));
    assert_eq!(validate_id(" 4050 "), Ok("4050"));
}

struct Fixture(PathBuf);

impl Fixture {
    fn v1() -> Self {
        let path = std::env::temp_dir().join(format!(
            "janus-v2-comicvine-{}-{}.db",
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
    comics: FixtureTransport,
    _fixture: Fixture,
}

impl Harness {
    async fn new(comics: Vec<FixtureRoute>, key: Option<&str>) -> Self {
        let fixture = Fixture::v1();
        let database = janus_v2::open_database(&fixture.0).await.unwrap();
        let comics = FixtureTransport::new(comics);
        let providers = Providers::new(
            Arc::new(TmdbClient::with_key(
                TmdbTransport::new(vec![]),
                Some("tmdb-key".into()),
            )),
            Arc::new(RawgClient::with_key(
                GameTransport::new(vec![]),
                Some("rawg-key".into()),
            )),
            Arc::new(GoogleBooksClient::with_key(
                BookTransport::new(vec![]),
                Some("books-key".into()),
            )),
            Arc::new(ComicvineClient::with_key(
                comics.clone(),
                key.map(str::to_owned),
            )),
        );
        let app = janus_v2::database_router_with_providers(database.clone(), providers);
        let session = init_session(&app).await;
        Self {
            database,
            app,
            session,
            comics,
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
                            "clientInfo": {"name": "comicvine-test", "version": "0"}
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

async fn web(app: &axum::Router, uri: &str) -> (StatusCode, String) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(uri)
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

async fn web_add(app: &axum::Router, form: &str) -> (StatusCode, String) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/search/add")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(form.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

async fn rows(database: &DatabaseConnection, watchlist_id: i64) -> Vec<sea_orm::QueryResult> {
    database
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT tmdb_id, source, media_type, title, parent_id, parent_title, episode, \
             poster_path, release_date, vote_average, runtime FROM watchlist_items \
             WHERE watchlist_id = ? ORDER BY custom_rank IS NULL, custom_rank, id",
            vec![watchlist_id.into()],
        ))
        .await
        .unwrap()
}

async fn comic_rows(database: &DatabaseConnection, watchlist_id: i64) -> Vec<sea_orm::QueryResult> {
    database
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT tmdb_id, source, media_type, title, parent_id, parent_title, episode, \
             poster_path, release_date, vote_average, runtime FROM watchlist_items \
             WHERE watchlist_id = ? AND source = 'comicvine' \
             ORDER BY custom_rank IS NULL, custom_rank, id",
            vec![watchlist_id.into()],
        ))
        .await
        .unwrap()
}

fn volume_response() -> Value {
    json!({"error": "OK", "results": {"name": "Canonical Volume"}})
}

fn issues_response() -> Value {
    json!({
        "error": "OK",
        "number_of_total_results": 2,
        "results": [
            {
                "id": 9001,
                "name": "First Issue",
                "issue_number": "1",
                "image": {"medium_url": "https://cdn.example/issue-1.jpg"},
                "cover_date": "2012-03-14",
                "description": "First plot"
            },
            {
                "id": 9002,
                "name": "Second Issue",
                "issue_number": "2",
                "cover_date": "2012-04-11"
            }
        ]
    })
}

fn empty_issues_response() -> Value {
    json!({"error": "OK", "number_of_total_results": 0, "results": []})
}

fn issue_response(id: u64, title: &str, volume_name: Option<&str>) -> Value {
    json!({
        "error": "OK",
        "results": {
            "id": id,
            "name": title,
            "issue_number": "1",
            "cover_date": "2012-03-14",
            "volume": {"id": 4050, "name": volume_name}
        }
    })
}

#[tokio::test]
async fn mcp_search_comic_reports_provider_fields_and_pages() {
    let harness = Harness::new(
        vec![FixtureRoute {
            path_contains: "/api/search/".into(),
            body: FixtureBody::Json(search_response()),
        }],
        Some("comic-key"),
    )
    .await;
    let found = tool_call(
        &harness.app,
        &harness.session,
        "search_media",
        json!({"query": "Saga", "mediaType": "comic", "page": 1}),
    )
    .await;
    assert_eq!(found["success"], true);
    assert_eq!(found["totalResults"], 41);
    assert_eq!(found["totalPages"], 3);
    let hit = &found["results"][0];
    assert_eq!(hit["provider"], "comicvine");
    assert_eq!(hit["providerId"], "4050");
    assert_eq!(hit["mediaType"], "comic");
    assert_eq!(hit["title"], "Saga");
    assert_eq!(hit["year"], "2012");
    assert_eq!(hit["posterImage"], "https://cdn.example/medium.jpg");
    let calls = harness.comics.calls();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].url.contains("query=Saga"));
    assert!(calls[0].url.contains("page=1"));
}

#[tokio::test]
async fn web_search_renders_the_comic_hit() {
    let harness = Harness::new(
        vec![FixtureRoute {
            path_contains: "/api/search/".into(),
            body: FixtureBody::Json(search_response()),
        }],
        Some("comic-key"),
    )
    .await;
    let (status, body) = web(&harness.app, "/v2/search?query=Saga&type=comic").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("class=\"search-hit\""));
    assert!(body.contains("value=\"comicvine\""));
    assert!(body.contains("value=\"comic\""));
    assert!(body.contains("Saga"));
}

#[tokio::test]
async fn web_add_comic_volume_expands_issues() {
    let harness = Harness::new(
        vec![
            FixtureRoute {
                path_contains: "/api/volume/".into(),
                body: FixtureBody::Json(volume_response()),
            },
            FixtureRoute {
                path_contains: "/api/issues/".into(),
                body: FixtureBody::Json(issues_response()),
            },
        ],
        Some("comic-key"),
    )
    .await;
    let (status, _) = web_add(
        &harness.app,
        "watchlistId=42&provider=comicvine&providerId=4050&mediaType=comic&title=Saga",
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let stored = rows(&harness.database, 42).await;
    assert_eq!(stored.len(), 2);
    assert_eq!(
        stored[0].try_get::<String>("", "parent_title").unwrap(),
        "Saga"
    );
    assert_eq!(
        stored[0].try_get::<String>("", "parent_id").unwrap(),
        "comicvine:4050"
    );
}

#[tokio::test]
async fn mcp_search_comic_without_a_key_is_provider_unavailable() {
    let harness = Harness::new(vec![], None).await;
    let found = tool_call(
        &harness.app,
        &harness.session,
        "search_media",
        json!({"query": "Saga", "mediaType": "comic", "page": 1}),
    )
    .await;
    assert_eq!(found["success"], false);
    assert_eq!(found["code"], "provider_unavailable");
    assert!(harness.comics.calls().is_empty());
}

#[tokio::test]
async fn mcp_volume_addition_expands_issues_then_reports_no_new_items() {
    let harness = Harness::new(
        vec![
            FixtureRoute {
                path_contains: "/api/volume/".into(),
                body: FixtureBody::Json(volume_response()),
            },
            FixtureRoute {
                path_contains: "/api/issues/".into(),
                body: FixtureBody::Json(issues_response()),
            },
        ],
        Some("comic-key"),
    )
    .await;
    let addition = json!({"additions": [
        {"watchlistId": 42, "provider": "comicvine", "providerId": "4050", "mediaType": "comic"}
    ]});
    let added = tool_call(
        &harness.app,
        &harness.session,
        "add_media_to_watchlists",
        addition.clone(),
    )
    .await;
    assert_eq!(added["results"][0]["code"], "added");
    assert_eq!(added["results"][0]["affectedCount"], 2);
    assert_eq!(
        added["results"][0]["message"],
        "Added 2 issues to watchlist"
    );

    let stored = rows(&harness.database, 42).await;
    assert_eq!(stored.len(), 2);
    let first = &stored[0];
    assert_eq!(first.try_get::<String>("", "source").unwrap(), "comicvine");
    assert_eq!(first.try_get::<String>("", "media_type").unwrap(), "comic");
    assert_eq!(first.try_get::<String>("", "title").unwrap(), "First Issue");
    assert_eq!(
        first.try_get::<String>("", "parent_id").unwrap(),
        "comicvine:4050"
    );
    assert_eq!(
        first.try_get::<String>("", "parent_title").unwrap(),
        "Canonical Volume"
    );
    assert_eq!(first.try_get::<String>("", "episode").unwrap(), "1");
    assert_eq!(
        first.try_get::<Option<String>>("", "poster_path").unwrap(),
        Some("https://cdn.example/issue-1.jpg".to_owned())
    );
    assert_eq!(
        first.try_get::<Option<String>>("", "release_date").unwrap(),
        Some("2012-03-14".to_owned())
    );
    assert_eq!(first.try_get::<f64>("", "vote_average").unwrap(), 0.0);
    assert_eq!(first.try_get::<i64>("", "runtime").unwrap(), 0);

    let repeated = tool_call(
        &harness.app,
        &harness.session,
        "add_media_to_watchlists",
        addition,
    )
    .await;
    assert_eq!(repeated["results"][0]["code"], "no_new_items");
    assert_eq!(repeated["results"][0]["affectedCount"], 0);
    assert_eq!(
        repeated["results"][0]["message"],
        "No new issues found for this volume"
    );
}

#[tokio::test]
async fn mcp_volume_with_no_issues_reports_no_issues() {
    let harness = Harness::new(
        vec![
            FixtureRoute {
                path_contains: "/api/volume/".into(),
                body: FixtureBody::Json(volume_response()),
            },
            FixtureRoute {
                path_contains: "/api/issues/".into(),
                body: FixtureBody::Json(empty_issues_response()),
            },
        ],
        Some("comic-key"),
    )
    .await;
    let result = tool_call(
        &harness.app,
        &harness.session,
        "add_media_to_watchlists",
        json!({"additions": [
            {"watchlistId": 42, "provider": "comicvine", "providerId": "4050", "mediaType": "comic"}
        ]}),
    )
    .await;
    assert_eq!(result["results"][0]["code"], "no_new_items");
    assert_eq!(result["results"][0]["affectedCount"], 0);
    assert_eq!(
        result["results"][0]["message"],
        "No issues found for this volume"
    );
    assert!(rows(&harness.database, 42).await.is_empty());
}

#[tokio::test]
async fn mcp_single_issue_stores_the_canonical_parent_then_duplicates() {
    let harness = Harness::new(
        vec![FixtureRoute {
            path_contains: "/api/issue/".into(),
            body: FixtureBody::Json(issue_response(9001, "Issue One", Some("Canonical Volume"))),
        }],
        Some("comic-key"),
    )
    .await;
    let addition = json!({"additions": [
        {"watchlistId": 42, "provider": "comicvine", "providerId": "9001", "mediaType": "comic_issue"}
    ]});
    let added = tool_call(
        &harness.app,
        &harness.session,
        "add_media_to_watchlists",
        addition.clone(),
    )
    .await;
    assert_eq!(added["results"][0]["code"], "added");
    assert_eq!(added["results"][0]["affectedCount"], 1);
    assert_eq!(added["results"][0]["message"], "Added 1 issue to watchlist");
    let stored = rows(&harness.database, 42).await;
    assert_eq!(stored.len(), 1);
    assert_eq!(
        stored[0].try_get::<String>("", "parent_id").unwrap(),
        "comicvine:4050"
    );
    assert_eq!(
        stored[0].try_get::<String>("", "parent_title").unwrap(),
        "Canonical Volume"
    );

    let duplicate = tool_call(
        &harness.app,
        &harness.session,
        "add_media_to_watchlists",
        addition,
    )
    .await;
    assert_eq!(duplicate["results"][0]["code"], "duplicate");
    assert_eq!(duplicate["results"][0]["affectedCount"], 0);
    assert_eq!(duplicate["results"][0]["message"], "Already in watchlist");
}

#[tokio::test]
async fn mcp_parented_comic_adds_one_issue_and_ignores_volume_expansion() {
    let harness = Harness::new(
        vec![FixtureRoute {
            path_contains: "/api/issue/".into(),
            body: FixtureBody::Json(issue_response(9002, "Issue Two", Some("Canonical Volume"))),
        }],
        Some("comic-key"),
    )
    .await;
    let result = tool_call(
        &harness.app,
        &harness.session,
        "add_media_to_watchlists",
        json!({"additions": [{
            "watchlistId": 42,
            "provider": "comicvine",
            "providerId": "9002",
            "mediaType": "comic",
            "parent": {"providerId": "4050", "title": "Agent supplied context"}
        }]}),
    )
    .await;
    assert_eq!(result["results"][0]["code"], "added");
    assert_eq!(result["results"][0]["affectedCount"], 1);
    let stored = rows(&harness.database, 42).await;
    assert_eq!(stored.len(), 1);
    assert_eq!(
        stored[0].try_get::<String>("", "parent_id").unwrap(),
        "comicvine:4050"
    );
    assert_eq!(
        stored[0].try_get::<String>("", "parent_title").unwrap(),
        "Canonical Volume"
    );
}

#[tokio::test]
async fn mcp_comic_with_a_title_only_parent_is_a_volume() {
    let harness = Harness::new(
        vec![
            FixtureRoute {
                path_contains: "/api/volume/".into(),
                body: FixtureBody::Json(json!({
                    "error": "OK",
                    "results": {"name": "Volume From Title"}
                })),
            },
            FixtureRoute {
                path_contains: "/api/issues/".into(),
                body: FixtureBody::Json(issues_response()),
            },
        ],
        Some("comic-key"),
    )
    .await;
    let result = tool_call(
        &harness.app,
        &harness.session,
        "add_media_to_watchlists",
        json!({"additions": [{
            "watchlistId": 42,
            "provider": "comicvine",
            "providerId": "4050",
            "mediaType": "comic",
            "parent": {"title": "Ignored For Volumes"}
        }]}),
    )
    .await;
    assert_eq!(result["results"][0]["code"], "added");
    assert_eq!(result["results"][0]["affectedCount"], 2);
    let stored = rows(&harness.database, 42).await;
    assert_eq!(
        stored[0].try_get::<String>("", "parent_title").unwrap(),
        "Volume From Title"
    );
}

#[tokio::test]
async fn mcp_custom_order_selected_issues_add_then_duplicate() {
    let harness = Harness::new(
        vec![
            FixtureRoute {
                path_contains: "4000-9001".into(),
                body: FixtureBody::Json(issue_response(9001, "First Selected Issue", None)),
            },
            FixtureRoute {
                path_contains: "4000-9002".into(),
                body: FixtureBody::Json(issue_response(
                    9002,
                    "Second Selected Issue",
                    Some("Canonical Volume"),
                )),
            },
        ],
        Some("comic-key"),
    )
    .await;
    let result = tool_call(
        &harness.app,
        &harness.session,
        "add_media_to_watchlists",
        json!({"additions": [
            {
                "watchlistId": 41,
                "provider": "comicvine",
                "providerId": "9001",
                "mediaType": "comic_issue",
                "parent": {"providerId": "   ", "title": "Agent supplied context"},
                "insertionPosition": "end"
            },
            {
                "watchlistId": 41,
                "provider": "comicvine",
                "providerId": "9002",
                "mediaType": "comic_issue",
                "insertionPosition": "end"
            },
            {
                "watchlistId": 41,
                "provider": "comicvine",
                "providerId": "9001",
                "mediaType": "comic_issue",
                "insertionPosition": "end"
            }
        ]}),
    )
    .await;
    assert_eq!(result["results"][0]["code"], "added");
    assert_eq!(result["results"][0]["affectedCount"], 1);
    assert_eq!(result["results"][1]["code"], "added");
    assert_eq!(result["results"][1]["affectedCount"], 1);
    assert_eq!(result["results"][2]["code"], "duplicate");
    assert_eq!(result["results"][2]["affectedCount"], 0);
    assert_eq!(result["results"][2]["success"], true);

    let stored = comic_rows(&harness.database, 41).await;
    let titles: Vec<String> = stored
        .iter()
        .map(|row| row.try_get::<String>("", "title").unwrap())
        .collect();
    assert_eq!(titles, ["First Selected Issue", "Second Selected Issue"]);
    assert_eq!(
        stored[0].try_get::<String>("", "parent_title").unwrap(),
        "Agent supplied context"
    );
    assert_eq!(
        stored[1].try_get::<String>("", "parent_title").unwrap(),
        "Canonical Volume"
    );
}

#[tokio::test]
async fn mcp_custom_order_volume_expansion_anchors_and_isolates_entries() {
    let harness = Harness::new(
        vec![
            FixtureRoute {
                path_contains: "/api/volume/".into(),
                body: FixtureBody::Json(volume_response()),
            },
            FixtureRoute {
                path_contains: "/api/issues/".into(),
                body: FixtureBody::Json(issues_response()),
            },
        ],
        Some("comic-key"),
    )
    .await;
    let result = tool_call(
        &harness.app,
        &harness.session,
        "add_media_to_watchlists",
        json!({"additions": [
            {
                "watchlistId": 41,
                "provider": "comicvine",
                "providerId": "4050",
                "mediaType": "comic",
                "insertionPosition": "beginning"
            },
            {
                "watchlistId": 41,
                "provider": "comicvine",
                "providerId": "not-a-volume",
                "mediaType": "comic"
            }
        ]}),
    )
    .await;
    assert_eq!(result["results"][0]["code"], "added");
    assert_eq!(result["results"][0]["affectedCount"], 2);
    assert_eq!(result["results"][1]["code"], "validation_error");

    let stored = rows(&harness.database, 41).await;
    assert_eq!(
        stored[0].try_get::<String>("", "source").unwrap(),
        "comicvine"
    );
    assert_eq!(
        stored[1].try_get::<String>("", "source").unwrap(),
        "comicvine"
    );
    assert!(rows(&harness.database, 41).await.len() > 2);
}

#[tokio::test]
async fn mcp_invalid_comic_parent_is_a_validation_error() {
    let harness = Harness::new(vec![], Some("comic-key")).await;
    let result = tool_call(
        &harness.app,
        &harness.session,
        "add_media_to_watchlists",
        json!({"additions": [{
            "watchlistId": 42,
            "provider": "comicvine",
            "providerId": "9001",
            "mediaType": "comic_issue",
            "parent": {"providerId": 42}
        }]}),
    )
    .await;
    assert_eq!(result["results"][0]["code"], "validation_error");
    assert_eq!(result["results"][0]["message"], "Invalid media addition.");
    assert!(harness.comics.calls().is_empty());
}

#[tokio::test]
async fn mcp_missing_key_on_volume_addition_is_not_configured() {
    let harness = Harness::new(vec![], None).await;
    let result = tool_call(
        &harness.app,
        &harness.session,
        "add_media_to_watchlists",
        json!({"additions": [
            {"watchlistId": 42, "provider": "comicvine", "providerId": "4050", "mediaType": "comic"}
        ]}),
    )
    .await;
    assert_eq!(result["results"][0]["code"], "provider_not_configured");
    assert_eq!(
        result["results"][0]["message"],
        "Comic additions are unavailable because the ComicVine integration is not configured."
    );
    assert!(harness.comics.calls().is_empty());
}

#[tokio::test]
async fn anime_and_manga_remain_unavailable() {
    let harness = Harness::new(vec![], Some("comic-key")).await;
    for media_type in ["anime", "manga"] {
        let found = tool_call(
            &harness.app,
            &harness.session,
            "search_media",
            json!({"query": "Cowboy Bebop", "mediaType": media_type}),
        )
        .await;
        assert_eq!(found["code"], "deprecated_media_type", "{media_type}");
    }
    let added = tool_call(
        &harness.app,
        &harness.session,
        "add_media_to_watchlists",
        json!({"additions": [
            {"watchlistId": 42, "provider": "anilist", "providerId": "1", "mediaType": "anime"}
        ]}),
    )
    .await;
    assert_eq!(added["results"][0]["code"], "unsupported");
    assert!(harness.comics.calls().is_empty());
}
