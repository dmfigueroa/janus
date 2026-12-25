use crate::common::seeded_memory_db;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use janus_v2::integrations::Providers;
use janus_v2::integrations::comicvine::{
    ComicvineCatalog, ComicvineClient, ComicvineFailure, FixtureBody, FixtureRoute, FixtureTransport, validate_id,
};
use janus_v2::integrations::google_books::{FixtureTransport as BookTransport, GoogleBooksClient};
use janus_v2::integrations::rawg::{FixtureTransport as GameTransport, RawgClient};
use janus_v2::integrations::tmdb::{FixtureTransport as TmdbTransport, TmdbClient};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

fn fixture_client(routes: Vec<FixtureRoute>) -> (ComicvineClient<FixtureTransport>, FixtureTransport) {
    let transport = FixtureTransport::new(routes);
    let client = ComicvineClient::with_key(transport.clone(), Some("test-comic-key".into()));
    (client, transport)
}

fn search_response() -> Value {
    json!({
        "error": "OK",
        "number_of_total_results": 41,
        "results": [{
            "id": 4050, "name": "Saga",
            "image": {"medium_url": "https://cdn.example/medium.jpg", "small_url": "https://cdn.example/small.jpg"},
            "start_year": "2012", "deck": "Deck text", "description": "Description text"
        }]
    })
}

fn issue_page(start: u64, count: u64, total: u32) -> Value {
    let results: Vec<Value> = (start..start + count)
        .map(|id| json!({"id": id, "name": format!("Issue {id}"), "issue_number": id.to_string()}))
        .collect();
    json!({"error": "OK", "number_of_total_results": total, "results": results})
}

fn offset_of(url: &str) -> u32 {
    url.split("offset=").nth(1).unwrap().chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap()
}

struct Harness {
    database: DatabaseConnection,
    app: axum::Router,
    session: String,
    comics: FixtureTransport,
}

impl Harness {
    async fn new(comics: Vec<FixtureRoute>, key: Option<&str>) -> Self {
        let database = seeded_memory_db().await;
        let comics = FixtureTransport::new(comics);
        let providers = Providers::new(
            Arc::new(TmdbClient::with_key(TmdbTransport::new(vec![]), Some("tmdb-key".into()))),
            Arc::new(RawgClient::with_key(GameTransport::new(vec![]), Some("rawg-key".into()))),
            Arc::new(GoogleBooksClient::with_key(BookTransport::new(vec![]), Some("books-key".into()))),
            Arc::new(ComicvineClient::with_key(comics.clone(), key.map(str::to_owned))),
        );
        let app = janus_v2::database_router_with_providers(database.clone(), providers);
        let session = crate::common::mcp_session(&app, "comicvine-test").await;
        Self { database, app, session, comics }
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

async fn web_add(app: &axum::Router, form: &str) -> (StatusCode, String) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/search/add")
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
            "SELECT tmdb_id, source, media_type, title, parent_id, parent_title, episode, poster_path, release_date, vote_average, runtime FROM watchlist_items WHERE watchlist_id = ? ORDER BY custom_rank IS NULL, custom_rank, id",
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
            {"id": 9001, "name": "First Issue", "issue_number": "1", "image": {"medium_url": "https://cdn.example/issue-1.jpg"}, "cover_date": "2012-03-14", "description": "First plot"},
            {"id": 9002, "name": "Second Issue", "issue_number": "2", "cover_date": "2012-04-11"}
        ]
    })
}

fn issue_response(id: u64, title: &str, volume_name: Option<&str>) -> Value {
    json!({"error": "OK", "results": {"id": id, "name": title, "issue_number": "1", "cover_date": "2012-03-14", "volume": {"id": 4050, "name": volume_name}}})
}

#[tokio::test]
async fn client_search_maps_fields_fallbacks_and_errors() {
    let (client, transport) = fixture_client(vec![FixtureRoute {
        path_contains: "/api/search/".into(),
        body: FixtureBody::Json(search_response()),
    }]);
    let page = client.search("Saga Volume", 2).await.unwrap();
    assert_eq!(page.total_results, 41);
    assert_eq!(
        (page.hits[0].id.as_str(), page.hits[0].title.as_str(), page.hits[0].poster.as_deref()),
        ("4050", "Saga", Some("https://cdn.example/medium.jpg"))
    );
    assert!(transport.calls()[0].url.contains("query=Saga%20Volume") && transport.calls()[0].url.contains("page=2"));

    let (fallback, _) = fixture_client(vec![FixtureRoute {
        path_contains: "/api/search/".into(),
        body: FixtureBody::Json(
            json!({"error": "OK", "number_of_total_results": 1, "results": [{"id": 1, "name": null, "image": {"medium_url": "", "small_url": "https://cdn.example/small.jpg"}, "start_year": "", "deck": "", "description": "Fallback overview"}]}),
        ),
    }]);
    let hit = &fallback.search("anything", 1).await.unwrap().hits[0];
    assert_eq!(
        (hit.title.as_str(), hit.poster.as_deref(), hit.year.as_deref(), hit.overview.as_deref()),
        ("Unknown Title", Some("https://cdn.example/small.jpg"), None, Some("Fallback overview"))
    );

    let (bad_key, _) = fixture_client(vec![FixtureRoute {
        path_contains: "/api/search/".into(),
        body: FixtureBody::Json(json!({"error": "Invalid API Key", "results": []})),
    }]);
    assert_eq!(bad_key.search("anything", 1).await.unwrap_err(), ComicvineFailure::Unavailable);
    let (bad_shape, _) = fixture_client(vec![FixtureRoute {
        path_contains: "/api/search/".into(),
        body: FixtureBody::Json(json!({"error": "OK", "results": "nope"})),
    }]);
    assert_eq!(bad_shape.search("anything", 1).await.unwrap_err(), ComicvineFailure::Unavailable);
}

#[tokio::test]
async fn client_issue_pages_concatenate_in_offset_order() {
    let (client, transport) = fixture_client(vec![
        FixtureRoute { path_contains: "offset=300".into(), body: FixtureBody::Json(issue_page(300, 50, 350)) },
        FixtureRoute { path_contains: "offset=200".into(), body: FixtureBody::Json(issue_page(200, 100, 350)) },
        FixtureRoute { path_contains: "offset=100".into(), body: FixtureBody::Json(issue_page(100, 100, 350)) },
        FixtureRoute { path_contains: "offset=0".into(), body: FixtureBody::Json(issue_page(0, 100, 350)) },
    ]);
    let issues = client.issues("4050").await.unwrap();
    assert_eq!(issues.len(), 350);
    assert_eq!(
        issues.into_iter().map(|issue| issue.id).collect::<Vec<_>>(),
        (0..350).map(|id| id.to_string()).collect::<Vec<_>>()
    );
    let mut offsets: Vec<u32> = transport.calls().iter().map(|call| offset_of(&call.url)).collect();
    offsets.sort_unstable();
    assert_eq!(offsets, [0, 100, 200, 300]);
}

#[tokio::test]
async fn client_volume_and_issue_details_handle_missing_key_and_invalid_ids() {
    let (client, transport) = fixture_client(vec![
        FixtureRoute {
            path_contains: "/api/volume/".into(),
            body: FixtureBody::Json(json!({"error": "OK", "results": {"name": null}})),
        },
        FixtureRoute {
            path_contains: "/api/issue/".into(),
            body: FixtureBody::Json(
                json!({"error": "OK", "results": {"id": 9001, "name": "Issue One", "issue_number": "7", "image": {"medium_url": "https://cdn.example/issue.jpg"}, "cover_date": "2012-03-14", "volume": {"id": 4050, "name": "Canonical Volume"}}}),
            ),
        },
    ]);
    assert_eq!(client.volume("4050").await.unwrap().title, "Unknown Title");
    let detail = client.issue("9001").await.unwrap();
    assert_eq!(
        (detail.issue.id.as_str(), detail.parent_id.as_str(), detail.parent_title.as_deref()),
        ("9001", "4050", Some("Canonical Volume"))
    );
    assert!(transport.calls()[1].url.contains("/api/issue/4000-9001/?format=json"));

    let unconfigured = ComicvineClient::with_key(FixtureTransport::new(vec![]), None);
    assert_eq!(unconfigured.issue("9001").await.unwrap_err(), ComicvineFailure::NotConfigured);

    let (empty_client, empty_transport) = fixture_client(vec![]);
    for id in ["..", "0", "01", "123,name:bar", "has space"] {
        assert_eq!(empty_client.issue(id).await.unwrap_err(), ComicvineFailure::Unavailable);
        assert_eq!(empty_client.volume(id).await.unwrap_err(), ComicvineFailure::Unavailable);
        assert_eq!(empty_client.issues(id).await.unwrap_err(), ComicvineFailure::Unavailable);
    }
    assert!(empty_transport.calls().is_empty());
    assert_eq!(validate_id(""), Err("Provider ID is required."));
    assert_eq!(validate_id("12a"), Err("Provider ID must be a positive decimal integer."));
    assert_eq!(validate_id("9007199254740992"), Err("Provider ID must be a positive decimal integer."));
    assert_eq!(validate_id(" 4050 "), Ok("4050"));
}

#[tokio::test]
async fn mcp_and_web_search_comic_hits_and_missing_key() {
    let harness = Harness::new(
        vec![FixtureRoute { path_contains: "/api/search/".into(), body: FixtureBody::Json(search_response()) }],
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
    assert_eq!(
        (found["success"].as_bool(), found["totalResults"].as_i64(), found["results"][0]["provider"].as_str()),
        (Some(true), Some(41), Some("comicvine"))
    );

    let web_resp = harness
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/search?query=Saga&type=comic")
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(web_resp.status(), StatusCode::OK);
    let html = String::from_utf8(web_resp.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(html.contains("class=\"search-hit\"") && html.contains("value=\"comicvine\"") && html.contains("Saga"));

    let missing_key = Harness::new(vec![], None).await;
    let unavailable = tool_call(
        &missing_key.app,
        &missing_key.session,
        "search_media",
        json!({"query": "Saga", "mediaType": "comic", "page": 1}),
    )
    .await;
    assert_eq!(unavailable["code"], "provider_unavailable");
    assert!(missing_key.comics.calls().is_empty());
}

#[tokio::test]
async fn web_add_comic_volume_expands_issues() {
    let harness = Harness::new(
        vec![
            FixtureRoute { path_contains: "/api/volume/".into(), body: FixtureBody::Json(volume_response()) },
            FixtureRoute { path_contains: "/api/issues/".into(), body: FixtureBody::Json(issues_response()) },
        ],
        Some("comic-key"),
    )
    .await;
    let (status, _) =
        web_add(&harness.app, "watchlistId=42&provider=comicvine&providerId=4050&mediaType=comic&title=Saga").await;
    assert_eq!(status, StatusCode::OK);
    let stored = rows(&harness.database, 42).await;
    assert_eq!(stored.len(), 2);
    assert_eq!(stored[0].try_get::<String>("", "parent_title").unwrap(), "Saga");
    assert_eq!(stored[0].try_get::<String>("", "parent_id").unwrap(), "comicvine:4050");
}

#[tokio::test]
async fn mcp_volume_addition_expands_issues_handles_empty_and_duplicates() {
    let harness = Harness::new(
        vec![
            FixtureRoute { path_contains: "/api/volume/".into(), body: FixtureBody::Json(volume_response()) },
            FixtureRoute { path_contains: "/api/issues/".into(), body: FixtureBody::Json(issues_response()) },
        ],
        Some("comic-key"),
    )
    .await;
    let addition = json!({"additions": [{"watchlistId": 42, "provider": "comicvine", "providerId": "4050", "mediaType": "comic"}]});
    let added = tool_call(&harness.app, &harness.session, "add_media_to_watchlists", addition.clone()).await;
    assert_eq!(
        (added["results"][0]["code"].as_str(), added["results"][0]["affectedCount"].as_i64()),
        (Some("added"), Some(2))
    );
    let stored = rows(&harness.database, 42).await;
    assert_eq!(stored[0].try_get::<String>("", "parent_title").unwrap(), "Canonical Volume");
    assert_eq!(
        stored[0].try_get::<Option<String>>("", "poster_path").unwrap(),
        Some("https://cdn.example/issue-1.jpg".to_owned())
    );
    let repeated = tool_call(&harness.app, &harness.session, "add_media_to_watchlists", addition).await;
    assert_eq!(repeated["results"][0]["code"], "no_new_items");

    let empty_harness = Harness::new(
        vec![
            FixtureRoute { path_contains: "/api/volume/".into(), body: FixtureBody::Json(volume_response()) },
            FixtureRoute {
                path_contains: "/api/issues/".into(),
                body: FixtureBody::Json(json!({"error": "OK", "number_of_total_results": 0, "results": []})),
            },
        ],
        Some("comic-key"),
    )
    .await;
    let empty_result = tool_call(&empty_harness.app, &empty_harness.session, "add_media_to_watchlists", json!({"additions": [{"watchlistId": 42, "provider": "comicvine", "providerId": "4050", "mediaType": "comic"}]})).await;
    assert_eq!(empty_result["results"][0]["message"], "No issues found for this volume");
}

#[tokio::test]
async fn mcp_single_issue_and_parent_disambiguation() {
    let harness = Harness::new(
        vec![
            FixtureRoute {
                path_contains: "4000-9001".into(),
                body: FixtureBody::Json(issue_response(9001, "Issue One", Some("Canonical Volume"))),
            },
            FixtureRoute {
                path_contains: "4000-9002".into(),
                body: FixtureBody::Json(issue_response(9002, "Issue Two", Some("Canonical Volume"))),
            },
        ],
        Some("comic-key"),
    )
    .await;

    let single = json!({"additions": [{"watchlistId": 42, "provider": "comicvine", "providerId": "9001", "mediaType": "comic_issue"}]});
    let added = tool_call(&harness.app, &harness.session, "add_media_to_watchlists", single.clone()).await;
    assert_eq!(
        (added["results"][0]["code"].as_str(), added["results"][0]["affectedCount"].as_i64()),
        (Some("added"), Some(1))
    );
    let stored = rows(&harness.database, 42).await;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].try_get::<String>("", "parent_id").unwrap(), "comicvine:4050");
    assert_eq!(stored[0].try_get::<String>("", "parent_title").unwrap(), "Canonical Volume");

    let dup = tool_call(&harness.app, &harness.session, "add_media_to_watchlists", single).await;
    assert_eq!(
        (dup["results"][0]["code"].as_str(), dup["results"][0]["affectedCount"].as_i64()),
        (Some("duplicate"), Some(0))
    );

    let parented = tool_call(&harness.app, &harness.session, "add_media_to_watchlists", json!({"additions": [{"watchlistId": 42, "provider": "comicvine", "providerId": "9002", "mediaType": "comic", "parent": {"providerId": "4050", "title": "Agent supplied context"}}]})).await;
    assert_eq!(
        (parented["results"][0]["code"].as_str(), parented["results"][0]["affectedCount"].as_i64()),
        (Some("added"), Some(1))
    );
    let stored = rows(&harness.database, 42).await;
    assert_eq!(stored.len(), 2);
    assert_eq!(stored[1].try_get::<String>("", "parent_id").unwrap(), "comicvine:4050");
    assert_eq!(stored[1].try_get::<String>("", "parent_title").unwrap(), "Canonical Volume");

    let volume_harness = Harness::new(
        vec![
            FixtureRoute {
                path_contains: "/api/volume/".into(),
                body: FixtureBody::Json(json!({"error": "OK", "results": {"name": "Volume From Title"}})),
            },
            FixtureRoute { path_contains: "/api/issues/".into(), body: FixtureBody::Json(issues_response()) },
        ],
        Some("comic-key"),
    )
    .await;
    let title_only = tool_call(&volume_harness.app, &volume_harness.session, "add_media_to_watchlists", json!({"additions": [{"watchlistId": 42, "provider": "comicvine", "providerId": "4050", "mediaType": "comic", "parent": {"title": "Ignored For Volumes"}}]})).await;
    assert_eq!(
        (title_only["results"][0]["code"].as_str(), title_only["results"][0]["affectedCount"].as_i64()),
        (Some("added"), Some(2))
    );
    assert_eq!(
        rows(&volume_harness.database, 42).await[0].try_get::<String>("", "parent_title").unwrap(),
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
                body: FixtureBody::Json(issue_response(9002, "Second Selected Issue", Some("Canonical Volume"))),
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
            {"watchlistId": 41, "provider": "comicvine", "providerId": "9001", "mediaType": "comic_issue", "parent": {"providerId": "   ", "title": "Agent supplied context"}, "insertionPosition": "end"},
            {"watchlistId": 41, "provider": "comicvine", "providerId": "9002", "mediaType": "comic_issue", "insertionPosition": "end"},
            {"watchlistId": 41, "provider": "comicvine", "providerId": "9001", "mediaType": "comic_issue", "insertionPosition": "end"}
        ]}),
    )
    .await;
    assert_eq!(
        (
            result["results"][0]["code"].as_str(),
            result["results"][1]["code"].as_str(),
            result["results"][2]["code"].as_str()
        ),
        (Some("added"), Some("added"), Some("duplicate"))
    );
}

#[tokio::test]
async fn mcp_custom_order_volume_expansion_anchors_and_isolates_entries() {
    let harness = Harness::new(
        vec![
            FixtureRoute { path_contains: "/api/volume/".into(), body: FixtureBody::Json(volume_response()) },
            FixtureRoute { path_contains: "/api/issues/".into(), body: FixtureBody::Json(issues_response()) },
        ],
        Some("comic-key"),
    )
    .await;
    let result = tool_call(
        &harness.app,
        &harness.session,
        "add_media_to_watchlists",
        json!({"additions": [
            {"watchlistId": 41, "provider": "comicvine", "providerId": "4050", "mediaType": "comic", "insertionPosition": "beginning"},
            {"watchlistId": 41, "provider": "comicvine", "providerId": "not-a-volume", "mediaType": "comic"}
        ]}),
    )
    .await;
    assert_eq!(
        (result["results"][0]["affectedCount"].as_i64(), result["results"][1]["code"].as_str()),
        (Some(2), Some("validation_error"))
    );
    assert_eq!(rows(&harness.database, 41).await[0].try_get::<String>("", "source").unwrap(), "comicvine");
}

#[tokio::test]
async fn mcp_invalid_parent_missing_key_and_deprecated_media() {
    let harness = Harness::new(vec![], Some("comic-key")).await;
    let invalid = tool_call(&harness.app, &harness.session, "add_media_to_watchlists", json!({"additions": [{"watchlistId": 42, "provider": "comicvine", "providerId": "9001", "mediaType": "comic_issue", "parent": {"providerId": 42}}]})).await;
    assert_eq!(invalid["results"][0]["code"], "validation_error");
    let dep_search = tool_call(
        &harness.app,
        &harness.session,
        "search_media",
        json!({"query": "Cowboy Bebop", "mediaType": "anime"}),
    )
    .await;
    assert_eq!(dep_search["code"], "deprecated_media_type");
    let dep_add = tool_call(
        &harness.app,
        &harness.session,
        "add_media_to_watchlists",
        json!({"additions": [{"watchlistId": 42, "provider": "anilist", "providerId": "1", "mediaType": "anime"}]}),
    )
    .await;
    assert_eq!(dep_add["results"][0]["code"], "unsupported");

    let unconfigured = Harness::new(vec![], None).await;
    let missing_key = tool_call(&unconfigured.app, &unconfigured.session, "add_media_to_watchlists", json!({"additions": [{"watchlistId": 42, "provider": "comicvine", "providerId": "4050", "mediaType": "comic"}]})).await;
    assert_eq!(missing_key["results"][0]["code"], "provider_not_configured");
    assert!(unconfigured.comics.calls().is_empty());
}
