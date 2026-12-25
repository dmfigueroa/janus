use crate::common::seeded_memory_db;
use http_body_util::BodyExt;
use janus_v2::Watchlists;
use janus_v2::addition::{MediaAddition, add_provider_media};
use janus_v2::integrations::Providers;
use janus_v2::integrations::comicvine::{ComicvineClient, FixtureTransport as ComicTransport};
use janus_v2::integrations::google_books::GoogleBooksClient;
use janus_v2::integrations::rawg::RawgClient;
use janus_v2::integrations::tmdb::{FixtureBody, FixtureRoute, FixtureTransport, TmdbClient};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};
use serde_json::{Value, json};
use std::sync::Arc;

fn canonical_movie() -> Value {
    json!({"title": "Canonical Movie Title", "poster_path": "/canonical-poster.jpg", "release_date": "2024-02-03", "vote_average": 8.7, "runtime": 127})
}

fn titled(title: &str) -> Value {
    json!({"title": title, "poster_path": null, "release_date": "2024-02-03", "vote_average": 1, "runtime": 90})
}

struct Harness {
    database: DatabaseConnection,
    transport: FixtureTransport,
    app: axum::Router,
    session: String,
}

impl Harness {
    async fn new(routes: Vec<FixtureRoute>, api_key: Option<String>) -> Self {
        let transport = FixtureTransport::new(routes);
        let database = seeded_memory_db().await;
        let app = janus_v2::database_router_with(
            database.clone(),
            Arc::new(TmdbClient::with_key(transport.clone(), api_key)),
        );
        let session = crate::common::mcp_session(&app, "media-add-test").await;
        Self { database, transport, app, session }
    }
}

async fn call(app: &axum::Router, session: &str, id: i64, arguments: Value) -> Value {
    let response = crate::common::rpc(
        app,
        json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": "add_media_to_watchlists", "arguments": arguments}}),
        Some(session),
    )
    .await;
    serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap()
}

fn structured(payload: &Value) -> Value {
    assert!(payload.get("error").is_none() && payload["result"]["isError"] != json!(true), "{payload}");
    let text: Value = serde_json::from_str(payload["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(text, payload["result"]["structuredContent"]);
    payload["result"]["structuredContent"].clone()
}

async fn query(database: &DatabaseConnection, sql: &str, values: Vec<sea_orm::Value>) -> Vec<sea_orm::QueryResult> {
    database.query_all_raw(Statement::from_sql_and_values(DbBackend::Sqlite, sql, values)).await.unwrap()
}

async fn movie_count(database: &DatabaseConnection, watchlist_id: i64, tmdb_id: &str) -> i64 {
    query(
        database,
        "SELECT count(*) AS total FROM watchlist_items WHERE watchlist_id = ? AND tmdb_id = ? AND media_type = 'movie'",
        vec![watchlist_id.into(), tmdb_id.to_owned().into()],
    )
    .await[0]
        .try_get("", "total")
        .unwrap()
}

#[tokio::test]
async fn media_add_movie_persists_canonical_metadata_and_deduplicates() {
    let harness = Harness::new(
        vec![FixtureRoute { path_contains: "/movie/550".into(), body: FixtureBody::Json(canonical_movie()) }],
        Some("test-tmdb-key".into()),
    )
    .await;
    let added = structured(
        &call(
            &harness.app,
            &harness.session,
            3,
            json!({"additions": [{"watchlistId": 42, "provider": "tmdb", "providerId": "550", "mediaType": "movie"}]}),
        )
        .await,
    );
    assert_eq!(
        (added["results"][0]["code"].as_str(), added["results"][0]["affectedCount"].as_i64()),
        (Some("added"), Some(1))
    );
    let rows = query(
        &harness.database,
        "SELECT title, poster_path, runtime FROM watchlist_items WHERE watchlist_id = 42 AND tmdb_id = '550'",
        vec![],
    )
    .await;
    assert_eq!(
        (
            rows[0].try_get::<String>("", "title").unwrap().as_str(),
            rows[0].try_get::<Option<i64>>("", "runtime").unwrap()
        ),
        ("Canonical Movie Title", Some(127))
    );
    let stamped =
        query(&harness.database, "SELECT last_item_added_at, updated_at FROM watchlists WHERE id = 42", vec![]).await;
    assert!(stamped[0].try_get::<Option<String>>("", "last_item_added_at").unwrap().is_some());
    assert!(stamped[0].try_get::<Option<String>>("", "updated_at").unwrap().is_some());

    let duplicate = structured(
        &call(
            &harness.app,
            &harness.session,
            4,
            json!({"additions": [{"watchlistId": 42, "provider": "tmdb", "providerId": "550", "mediaType": "movie"}]}),
        )
        .await,
    );
    assert_eq!(
        (duplicate["results"][0]["code"].as_str(), duplicate["results"][0]["affectedCount"].as_i64()),
        (Some("duplicate"), Some(0))
    );
    assert_eq!(harness.transport.calls().len(), 1);
}

#[tokio::test]
async fn media_add_custom_order_validation_and_beginning_insert() {
    let harness = Harness::new(
        vec![FixtureRoute { path_contains: "/movie/550".into(), body: FixtureBody::Json(canonical_movie()) }],
        Some("test-tmdb-key".into()),
    )
    .await;
    let choice = structured(
        &call(
            &harness.app,
            &harness.session,
            4,
            json!({"additions": [{"watchlistId": 41, "provider": "tmdb", "providerId": "550", "mediaType": "movie"}]}),
        )
        .await,
    );
    assert_eq!(choice["results"][0]["code"], "insertion_choice_required");

    let anchor = structured(&call(&harness.app, &harness.session, 5, json!({"additions": [{"watchlistId": 42, "provider": "tmdb", "providerId": "550", "mediaType": "movie", "insertionPosition": "before", "referenceItemId": 101}]})).await);
    assert_eq!(anchor["results"][0]["code"], "not_custom_mode");
    assert!(harness.transport.calls().is_empty());

    let added = structured(&call(&harness.app, &harness.session, 6, json!({"additions": [{"watchlistId": 41, "provider": "tmdb", "providerId": "550", "mediaType": "movie", "insertionPosition": "beginning"}]})).await);
    assert_eq!(added["results"][0]["code"], "added");
    let ranks: Vec<(String, i64)> = query(
        &harness.database,
        "SELECT tmdb_id, custom_rank FROM watchlist_items WHERE watchlist_id = 41 ORDER BY custom_rank",
        vec![],
    )
    .await
    .iter()
    .map(|row| (row.try_get("", "tmdb_id").unwrap(), row.try_get("", "custom_rank").unwrap()))
    .collect();
    assert_eq!(ranks, vec![("550".into(), 1), ("ep-2".into(), 2), ("ep-1".into(), 3), ("book-1".into(), 4)]);
}

#[tokio::test]
async fn media_add_invalid_reference_writes_no_row() {
    let harness = Harness::new(
        vec![FixtureRoute { path_contains: "/movie/551".into(), body: FixtureBody::Json(canonical_movie()) }],
        Some("test-tmdb-key".into()),
    )
    .await;
    let invalid = structured(&call(&harness.app, &harness.session, 7, json!({"additions": [{"watchlistId": 41, "provider": "tmdb", "providerId": "551", "mediaType": "movie", "insertionPosition": "before", "referenceItemId": 999}]})).await);
    assert_eq!(invalid["results"][0]["code"], "invalid_reference");
    assert_eq!(movie_count(&harness.database, 41, "551").await, 0);
}

#[tokio::test]
async fn media_add_malformed_movie_and_missing_watchlist_preserve_db() {
    let harness = Harness::new(
        vec![FixtureRoute { path_contains: "/movie/404".into(), body: FixtureBody::Json(json!({"invalid": true})) }],
        Some("test-tmdb-key".into()),
    )
    .await;
    let batch = structured(&call(&harness.app, &harness.session, 3, json!({"additions": [{"watchlistId": 42, "provider": "tmdb", "providerId": "404", "mediaType": "movie"}, {"watchlistId": 999999, "provider": "tmdb", "providerId": "404", "mediaType": "movie"}]})).await);
    assert_eq!(
        (batch["results"][0]["code"].as_str(), batch["results"][1]["code"].as_str()),
        (Some("provider_unavailable"), Some("not_found"))
    );
    assert_eq!(movie_count(&harness.database, 42, "404").await, 0);
}

#[tokio::test]
async fn media_add_batch_isolates_internal_error() {
    let harness = Harness::new(
        vec![
            FixtureRoute { path_contains: "/movie/700".into(), body: FixtureBody::Json(titled("Keep this addition")) },
            FixtureRoute { path_contains: "/movie/701".into(), body: FixtureBody::Json(titled("Fail this addition")) },
            FixtureRoute { path_contains: "/movie/702".into(), body: FixtureBody::Json(titled("Keep this addition")) },
        ],
        Some("test-tmdb-key".into()),
    )
    .await;
    harness.database.execute_raw(Statement::from_sql_and_values(DbBackend::Sqlite, "CREATE TRIGGER fail_one_addition BEFORE INSERT ON watchlist_items WHEN NEW.title = 'Fail this addition' BEGIN SELECT RAISE(ABORT, 'forced defect'); END", vec![])).await.unwrap();
    let additions: Vec<Value> = ["700", "701", "702"]
        .into_iter()
        .map(|id| json!({"watchlistId": 42, "provider": "tmdb", "providerId": id, "mediaType": "movie"}))
        .collect();
    let isolated = structured(&call(&harness.app, &harness.session, 5, json!({ "additions": additions })).await);
    assert_eq!(
        (
            isolated["results"][0]["code"].as_str(),
            isolated["results"][1]["code"].as_str(),
            isolated["results"][2]["code"].as_str()
        ),
        (Some("added"), Some("internal_error"), Some("added"))
    );
    assert_eq!(
        (
            movie_count(&harness.database, 42, "700").await,
            movie_count(&harness.database, 42, "701").await,
            movie_count(&harness.database, 42, "702").await
        ),
        (1, 0, 1)
    );
}

#[tokio::test]
async fn media_add_missing_keys_do_not_call_or_write() {
    let harness = Harness::new(vec![], None).await;
    let missing = structured(
        &call(
            &harness.app,
            &harness.session,
            3,
            json!({"additions": [{"watchlistId": 42, "provider": "tmdb", "providerId": "550", "mediaType": "movie"}]}),
        )
        .await,
    );
    assert_eq!(missing["results"][0]["code"], "provider_not_configured");
    assert!(harness.transport.calls().is_empty());

    let lists = Watchlists(seeded_memory_db().await);
    let providers =
        Providers::tmdb_only(Arc::new(TmdbClient::with_key(FixtureTransport::new(vec![]), Some("unused".into()))));
    for addition in [
        MediaAddition::Game { watchlist_id: 42, rawg_id: "3498".into(), insertion: None },
        MediaAddition::Book { watchlist_id: 42, google_books_id: "book-42".into(), insertion: None },
        MediaAddition::ComicVolume {
            watchlist_id: 42,
            volume_id: "4050".into(),
            title: String::new(),
            insertion: None,
        },
    ] {
        assert_eq!(add_provider_media(&lists, &providers, &addition).await.code(), "provider_not_configured");
    }
}

#[tokio::test]
async fn media_add_other_providers_unavailable() {
    let lists = Watchlists(seeded_memory_db().await);
    let providers = Providers::new(
        Arc::new(TmdbClient::with_key(FixtureTransport::new(vec![]), Some("unused".into()))),
        Arc::new(RawgClient::with_key(
            janus_v2::integrations::rawg::FixtureTransport::new(vec![]),
            Some("rawg-key".into()),
        )),
        Arc::new(GoogleBooksClient::with_key(
            janus_v2::integrations::google_books::FixtureTransport::new(vec![]),
            Some("books-key".into()),
        )),
        Arc::new(ComicvineClient::with_key(ComicTransport::new(vec![]), Some("comic-key".into()))),
    );
    for addition in [
        MediaAddition::Game { watchlist_id: 42, rawg_id: "3498".into(), insertion: None },
        MediaAddition::Book { watchlist_id: 42, google_books_id: "book-42".into(), insertion: None },
        MediaAddition::ComicVolume {
            watchlist_id: 42,
            volume_id: "4050".into(),
            title: "Saga".into(),
            insertion: None,
        },
    ] {
        assert_eq!(add_provider_media(&lists, &providers, &addition).await.code(), "provider_unavailable");
    }
}

#[tokio::test]
async fn media_add_deprecated_and_empty_additions() {
    let harness = Harness::new(vec![], Some("test-tmdb-key".into())).await;
    assert_eq!(
        call(&harness.app, &harness.session, 3, json!({"additions": []})).await["result"]["isError"],
        json!(true)
    );
    let lists = Watchlists(seeded_memory_db().await);
    let providers =
        Providers::tmdb_only(Arc::new(TmdbClient::with_key(FixtureTransport::new(vec![]), Some("unused".into()))));
    assert_eq!(
        add_provider_media(&lists, &providers, &MediaAddition::Deprecated { watchlist_id: 42, insertion: None })
            .await
            .code(),
        "unsupported"
    );
    assert_eq!(
        add_provider_media(&lists, &providers, &MediaAddition::Deprecated { watchlist_id: 41, insertion: None })
            .await
            .code(),
        "insertion_choice_required"
    );
}
