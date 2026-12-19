use crate::common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{Fixture, body, change_v1, mcp_session, result, rpc, schema_snapshot};
use serde_json::{Value, json};
use tower::ServiceExt;

#[tokio::test]
async fn web_edit_item_htmx_form() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);

    let edit_form = app
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/items/102/edit")
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(edit_form.status(), StatusCode::OK);
    assert_eq!(edit_form.headers()["vary"], "HX-Request, Accept");
    let form_html = body(edit_form).await;
    assert!(form_html.contains("id=\"item-edit-form\""), "{form_html}");
    assert!(form_html.contains("value=\"Second\""), "{form_html}");
    assert!(form_html.contains("value=\"2020-02-02\""), "{form_html}");
    assert!(form_html.contains("value=\"/poster.jpg\""), "{form_html}");
    assert!(
        form_html.contains("src=\"https://image.tmdb.org/t/p/w500/poster.jpg\""),
        "{form_html}"
    );
    assert!(
        form_html.contains("referrerpolicy=\"no-referrer\""),
        "{form_html}"
    );
}

#[tokio::test]
async fn web_edit_item_json_form() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);

    let edit_form_json = app
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/items/102/edit")
                .header("accept", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(edit_form_json.status(), StatusCode::OK);
    assert_eq!(edit_form_json.headers()["vary"], "HX-Request, Accept");
    assert_eq!(
        serde_json::from_str::<Value>(&body(edit_form_json).await).unwrap(),
        json!({
            "watchlistId": 41,
            "watchlistItemId": 102,
            "mediaType": "episode",
            "title": "Second",
            "parentTitle": "A Show",
            "authors": null,
            "season": null,
            "episode": "2",
            "releaseDate": "2020-02-02",
            "runtime": null,
            "voteAverage": null,
            "posterPath": "/poster.jpg"
        })
    );
}

#[tokio::test]
async fn web_edit_item_missing_form_is_not_found() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);

    let missing_form = app
        .oneshot(
            Request::builder()
                .uri("/watchlists/42/items/101/edit")
                .header("accept", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_form.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        serde_json::from_str::<Value>(&body(missing_form).await).unwrap()["code"],
        "not_found"
    );
}

#[tokio::test]
async fn web_edit_item_invalid_htmx_keeps_draft() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);

    let invalid_htmx = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/101")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(
                    "title=Draft+Title&releaseDate=2025-02-29&posterPath=http%3A%2F%2Finvalid.example%2Fp.jpg",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(invalid_htmx.status(), StatusCode::OK);
    assert_eq!(invalid_htmx.headers()["vary"], "HX-Request, Accept");
    let invalid_html = body(invalid_htmx).await;
    assert!(
        invalid_html.contains("Release date must be a valid calendar date."),
        "{invalid_html}"
    );
    assert!(
        invalid_html.contains("value=\"Draft Title\""),
        "{invalid_html}"
    );
    assert!(
        invalid_html.contains("value=\"2025-02-29\""),
        "{invalid_html}"
    );
    assert!(
        invalid_html.contains("value=\"http://invalid.example/p.jpg\""),
        "{invalid_html}"
    );
    assert!(
        !invalid_html.contains("src=\"http://invalid.example/p.jpg\""),
        "{invalid_html}"
    );
}

#[tokio::test]
async fn web_edit_item_json_empty_string_is_validation_error() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);

    let invalid_json_empty_string = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/101")
                .header("content-type", "application/json")
                .body(Body::from(json!({"releaseDate": ""}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(invalid_json_empty_string.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        invalid_json_empty_string.headers()["vary"],
        "HX-Request, Accept"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&body(invalid_json_empty_string).await).unwrap()["code"],
        "validation_error"
    );
}

#[tokio::test]
async fn web_edit_item_htmx_save_triggers_saved() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let schema_before = schema_snapshot(&database).await;
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database.clone());

    let before_detail = lists.detail(41).await.unwrap().unwrap();
    let before_item_101 = before_detail
        .items
        .iter()
        .find(|item| item.id == 101)
        .unwrap()
        .clone();

    let htmx_saved = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/101")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(
                    "title=++Trimmed+From+V2++&releaseDate=2025&posterPath=https%3A%2F%2Fimages.example.com%2Fv2-edited.jpg",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(htmx_saved.status(), StatusCode::OK);
    assert_eq!(htmx_saved.headers()["hx-reswap"], "none");
    assert_eq!(htmx_saved.headers()["vary"], "HX-Request, Accept");
    let trigger: Value =
        serde_json::from_str(htmx_saved.headers()["hx-trigger"].to_str().unwrap()).unwrap();
    assert!(
        body(htmx_saved)
            .await
            .contains("Changes saved successfully")
    );
    assert_eq!(trigger["watchlist-item-saved"]["watchlistId"], 41);
    assert_eq!(trigger["watchlist-item-saved"]["watchlistItemId"], 101);

    let after_detail = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(
        after_detail.watchlist.watchlist.updated_at,
        before_detail.watchlist.watchlist.updated_at
    );
    assert_eq!(
        after_detail.watchlist.watchlist.last_watched_at,
        before_detail.watchlist.watchlist.last_watched_at
    );
    let after_item_101 = after_detail
        .items
        .iter()
        .find(|item| item.id == 101)
        .unwrap();
    assert_eq!(after_item_101.title, "Trimmed From V2");
    assert_eq!(after_item_101.release_date.as_deref(), Some("2025"));
    assert_eq!(
        after_item_101.poster_path.as_deref(),
        Some("https://images.example.com/v2-edited.jpg")
    );
    assert_eq!(after_item_101.tmdb_id, before_item_101.tmdb_id);
    assert_eq!(after_item_101.source, before_item_101.source);
    assert_eq!(after_item_101.media_type, before_item_101.media_type);
    assert_eq!(after_item_101.custom_rank, before_item_101.custom_rank);
    assert_eq!(after_item_101.is_watched, before_item_101.is_watched);
    assert_eq!(after_item_101.added_at, before_item_101.added_at);
    assert_eq!(
        after_detail
            .watchlist
            .stats
            .next_unwatched
            .as_ref()
            .unwrap()
            .title,
        "Trimmed From V2"
    );
    assert_eq!(
        after_detail.watchlist.stats.cover_image.as_deref(),
        Some("https://images.example.com/v2-edited.jpg")
    );

    let summaries = lists.all_summaries().await.unwrap();
    let summary_41 = summaries
        .iter()
        .find(|summary| summary.watchlist.id == 41)
        .unwrap();
    assert_eq!(
        summary_41.stats.next_unwatched.as_ref().unwrap().title,
        "Trimmed From V2"
    );
    assert_eq!(
        summary_41.stats.cover_image.as_deref(),
        Some("https://images.example.com/v2-edited.jpg")
    );

    assert_eq!(schema_before, schema_snapshot(&database).await);
}

#[tokio::test]
async fn web_edit_item_non_htmx_save_redirects() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database);

    let prg_clear = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/102")
                .header("accept", "text/html")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("title=Second&releaseDate=&posterPath="))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(prg_clear.status(), StatusCode::SEE_OTHER);
    assert_eq!(prg_clear.headers()["location"], "/watchlists/41");
    assert_eq!(prg_clear.headers()["vary"], "HX-Request, Accept");

    let after_item_102 = lists.item(41, 102).await.unwrap().unwrap();
    assert_eq!(after_item_102.title, "Second");
    assert_eq!(after_item_102.release_date, None);
    assert_eq!(after_item_102.poster_path, None);
}

#[tokio::test]
async fn web_edit_item_json_partial_preserves_unmodified_columns() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database);

    let before_item_103 = lists.item(41, 103).await.unwrap().unwrap();

    let json_partial = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/103")
                .header("content-type", "application/json")
                .body(Body::from(json!({"title": "  Renamed Book  "}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(json_partial.status(), StatusCode::OK);
    assert_eq!(json_partial.headers()["vary"], "HX-Request, Accept");
    assert_eq!(
        serde_json::from_str::<Value>(&body(json_partial).await).unwrap(),
        json!({
            "success": true,
            "code": "edited",
            "message": "Watchlist item edited.",
            "watchlistId": 41,
            "watchlistItemId": 103
        })
    );

    let after_item_103 = lists.item(41, 103).await.unwrap().unwrap();
    assert_eq!(after_item_103.title, "Renamed Book");
    assert_eq!(after_item_103.poster_path, before_item_103.poster_path);
    assert_eq!(after_item_103.release_date, before_item_103.release_date);
    assert_eq!(
        after_item_103.poster_path.as_deref(),
        Some("https://images.example/poster.jpg")
    );
}

#[tokio::test]
async fn web_edit_item_v1_reads_edited_items() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);

    let htmx_saved = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/101")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(
                    "title=++Trimmed+From+V2++&releaseDate=2025&posterPath=https%3A%2F%2Fimages.example.com%2Fv2-edited.jpg",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(htmx_saved.status(), StatusCode::OK);

    let prg_clear = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/102")
                .header("accept", "text/html")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("title=Second&releaseDate=&posterPath="))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(prg_clear.status(), StatusCode::SEE_OTHER);

    change_v1(&fixture, "check-v2-edited-items");
}

#[tokio::test]
async fn web_edit_item_database_failure_rerenders_draft() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);

    change_v1(&fixture, "reject-item-title");
    let db_error = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/101")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("title=Will+Abort&releaseDate=2026"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(db_error.status(), StatusCode::OK);
    let db_error_html = body(db_error).await;
    assert!(
        db_error_html.contains("Failed to save changes. Please try again."),
        "{db_error_html}"
    );
    assert!(
        db_error_html.contains("value=\"Will Abort\""),
        "{db_error_html}"
    );
    assert!(db_error_html.contains("value=\"2026\""), "{db_error_html}");
}

#[tokio::test]
async fn release_order_edit_updates_order_token_next_unwatched_cover() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release");
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database);

    let before = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(
        before.items.iter().map(|item| item.id).collect::<Vec<_>>(),
        vec![101, 102, 103]
    );
    assert_eq!(
        before.watchlist.stats.next_unwatched.as_ref().unwrap().id,
        101
    );
    let token_before = before.order_token.clone();

    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/103")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "releaseDate": "2018-05-01",
                        "posterPath": "/earliest-cover.jpg"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let after = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(
        after.items.iter().map(|item| item.id).collect::<Vec<_>>(),
        vec![103, 101, 102]
    );
    assert_ne!(after.order_token, token_before);
    assert_eq!(
        after.watchlist.stats.next_unwatched.as_ref().unwrap().id,
        103
    );
    assert_eq!(
        after.watchlist.stats.cover_image.as_deref(),
        Some("/earliest-cover.jpg")
    );
}

#[tokio::test]
async fn release_order_edit_v1_round_trip() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "release");
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database);

    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/103")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "releaseDate": "2018-05-01",
                        "posterPath": "/earliest-cover.jpg"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    change_v1(&fixture, "v1-edit-item");
    let after_v1 = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(after_v1.items[0].id, 103);
    assert_eq!(after_v1.items[0].title, "Edited From V1");
    assert_eq!(
        after_v1.items[0].release_date.as_deref(),
        Some("2019-06-15")
    );
    assert_eq!(
        after_v1.items[0].poster_path.as_deref(),
        Some("/from-v1.jpg")
    );
}

#[tokio::test]
async fn mcp_edit_watchlist_items_tool_schema_annotations() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);

    let session = mcp_session(&app, "edit-item-mcp-schema").await;

    let listed = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            Some(&session),
        )
        .await,
    )
    .await;
    let edit_tool = listed["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "edit_watchlist_items")
        .unwrap();
    assert_eq!(edit_tool["annotations"]["readOnlyHint"], false);
    assert_eq!(edit_tool["annotations"]["destructiveHint"], false);
    assert_eq!(edit_tool["annotations"]["idempotentHint"], false);
    assert!(
        edit_tool["description"]
            .as_str()
            .unwrap()
            .contains("title, release date, and poster image")
    );
    assert_eq!(
        edit_tool["inputSchema"]["properties"]["edits"]["items"]["properties"]["posterImage"]["type"],
        json!(["string", "null"])
    );
    assert_eq!(
        edit_tool["outputSchema"]["properties"]["results"]["items"]["required"],
        json!(["index", "success", "code", "message"])
    );
}

#[tokio::test]
async fn mcp_edit_watchlist_items_rejects_malformed_batches() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);

    let session = mcp_session(&app, "edit-item-mcp-reject").await;

    for malformed in [
        json!({"edits": []}),
        json!({"edits": [{"watchlistId": 41, "watchlistItemId": 101, "title": null}]}),
        json!({"edits": [{"watchlistId": "41", "watchlistItemId": 101, "title": "Bad"}]}),
        json!({"edits": [{"watchlistId": 41, "watchlistItemId": 101, "posterImage": 123}]}),
    ] {
        let rejected = result(
            rpc(
                &app,
                json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"edit_watchlist_items","arguments":malformed}}),
                Some(&session),
            )
            .await,
        )
        .await;
        assert_eq!(rejected["isError"], true, "{rejected}");
    }
}

#[tokio::test]
async fn mcp_edit_watchlist_items_ordered_batch_outcomes() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database);

    let session = mcp_session(&app, "edit-item-mcp-batch").await;

    let batch = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"edit_watchlist_items","arguments":{"edits":[
                {
                    "watchlistId": 41,
                    "watchlistItemId": 101,
                    "title": "  Edited via MCP  ",
                    "releaseDate": "2025-02-03",
                    "posterImage": "https://images.example.com/edited.jpg"
                },
                {
                    "watchlistId": 41,
                    "watchlistItemId": 999999,
                    "title": "Missing",
                    "releaseDate": null,
                    "posterImage": null
                },
                {
                    "watchlistId": 41,
                    "watchlistItemId": 101,
                    "title": "   "
                },
                {
                    "watchlistId": 41,
                    "watchlistItemId": 101,
                    "posterImage": "http://insecure.example.com/poster.jpg"
                },
                {
                    "watchlistId": 41,
                    "watchlistItemId": 101,
                    "releaseDate": ""
                },
                {
                    "watchlistId": 41,
                    "watchlistItemId": 101,
                    "posterImage": ""
                },
                {
                    "watchlistId": 41,
                    "watchlistItemId": 101
                },
                {
                    "watchlistId": 41,
                    "watchlistItemId": 102,
                    "releaseDate": null,
                    "posterImage": null
                }
            ]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert!(batch.get("isError").is_none());
    let results = batch["structuredContent"]["results"].as_array().unwrap();
    assert_eq!(results.len(), 8);
    assert_eq!(
        results[0],
        json!({
            "index": 0,
            "success": true,
            "code": "edited",
            "message": "Watchlist item edited.",
            "watchlistId": 41,
            "watchlistItemId": 101
        })
    );
    assert_eq!(
        results[1],
        json!({
            "index": 1,
            "success": false,
            "code": "not_found",
            "message": "Watchlist item not found.",
            "watchlistId": 41,
            "watchlistItemId": 999999
        })
    );
    assert_eq!(results[2]["code"], "validation_error");
    assert_eq!(results[2]["message"], "Title is required.");
    assert_eq!(results[3]["code"], "validation_error");
    assert_eq!(
        results[3]["message"],
        "Poster image must be an HTTPS URL or a provider path beginning with /."
    );
    assert_eq!(results[4]["code"], "validation_error");
    assert_eq!(
        results[4]["message"],
        "Release date must be YYYY or YYYY-MM-DD."
    );
    assert_eq!(results[5]["code"], "validation_error");
    assert_eq!(
        results[5]["message"],
        "Poster image must be an HTTPS URL or a provider path beginning with /."
    );
    assert_eq!(results[6]["code"], "validation_error");
    assert_eq!(results[6]["message"], "No fields to update.");
    assert_eq!(results[7]["code"], "edited");
    assert_eq!(results[7]["watchlistItemId"], 102);

    let persisted_101 = lists.item(41, 101).await.unwrap().unwrap();
    assert_eq!(persisted_101.title, "Edited via MCP");
    assert_eq!(persisted_101.release_date.as_deref(), Some("2025-02-03"));
    assert_eq!(
        persisted_101.poster_path.as_deref(),
        Some("https://images.example.com/edited.jpg")
    );
    let persisted_102 = lists.item(41, 102).await.unwrap().unwrap();
    assert_eq!(persisted_102.title, "Second");
    assert_eq!(persisted_102.release_date, None);
    assert_eq!(persisted_102.poster_path, None);
}

#[tokio::test]
async fn mcp_edit_watchlist_items_batch_isolates_internal_error() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database);

    let session = mcp_session(&app, "edit-item-mcp-isolate").await;

    change_v1(&fixture, "reject-item-title");
    let isolated_error = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"edit_watchlist_items","arguments":{"edits":[
                {"watchlistId": 41, "watchlistItemId": 101, "title": "Aborted"},
                {"watchlistId": 41, "watchlistItemId": 103, "title": "Survives"}
            ]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let isolated_results = isolated_error["structuredContent"]["results"]
        .as_array()
        .unwrap();
    assert_eq!(isolated_results[0]["code"], "internal_error");
    assert_eq!(isolated_results[1]["code"], "edited");
    assert_eq!(
        lists.item(41, 103).await.unwrap().unwrap().title,
        "Survives"
    );
}

async fn insert_test_item(
    database: &sea_orm::DatabaseConnection,
    id: i64,
    tmdb_id: &str,
    media_type: &str,
    title: &str,
) {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};
    database
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "INSERT INTO watchlist_items (id, watchlist_id, tmdb_id, source, media_type, title, is_watched) VALUES (?, 41, ?, 'custom', ?, ?, 0)",
            [id.into(), tmdb_id.into(), media_type.into(), title.into()],
        ))
        .await
        .unwrap();
}

#[tokio::test]
async fn web_edit_item_form_renders_media_specific_fields() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    insert_test_item(&database, 201, "m-1", "movie", "Blade Runner").await;
    insert_test_item(&database, 202, "g-1", "game", "Hades").await;
    insert_test_item(&database, 203, "c-1", "comic", "Saga #1").await;
    insert_test_item(&database, 204, "a-1", "anime", "Asteroid Blues").await;
    insert_test_item(&database, 205, "mg-1", "manga", "Black Swordsman").await;
    let app = janus_v2::database_router(database);

    let fetch_form = |item_id: i64| {
        let app = app.clone();
        async move {
            let response = app
                .oneshot(
                    Request::builder()
                        .uri(format!("/watchlists/41/items/{item_id}/edit"))
                        .header("hx-request", "true")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            body(response).await
        }
    };

    let episode_html = fetch_form(102).await;
    assert!(episode_html.contains(">Episode</p>"), "{episode_html}");
    assert!(
        episode_html.contains("name=\"parentTitle\""),
        "{episode_html}"
    );
    assert!(episode_html.contains(">Show</label>"), "{episode_html}");
    assert!(episode_html.contains("name=\"season\""), "{episode_html}");
    assert!(episode_html.contains("name=\"episode\""), "{episode_html}");
    assert!(episode_html.contains(">Air date</label>"), "{episode_html}");
    assert!(episode_html.contains("name=\"runtime\""), "{episode_html}");
    assert!(
        episode_html.contains("name=\"voteAverage\""),
        "{episode_html}"
    );
    assert!(!episode_html.contains("name=\"authors\""), "{episode_html}");

    let book_html = fetch_form(103).await;
    assert!(book_html.contains(">Book</p>"), "{book_html}");
    assert!(book_html.contains("name=\"authors\""), "{book_html}");
    assert!(book_html.contains(">Published date</label>"), "{book_html}");
    assert!(book_html.contains("name=\"voteAverage\""), "{book_html}");
    assert!(book_html.contains(">Cover image</label>"), "{book_html}");
    assert!(!book_html.contains("name=\"parentTitle\""), "{book_html}");
    assert!(!book_html.contains("name=\"season\""), "{book_html}");
    assert!(!book_html.contains("name=\"runtime\""), "{book_html}");

    let movie_html = fetch_form(201).await;
    assert!(movie_html.contains(">Movie</p>"), "{movie_html}");
    assert!(movie_html.contains("name=\"runtime\""), "{movie_html}");
    assert!(movie_html.contains("name=\"voteAverage\""), "{movie_html}");
    assert!(!movie_html.contains("name=\"parentTitle\""), "{movie_html}");
    assert!(!movie_html.contains("name=\"authors\""), "{movie_html}");

    let game_html = fetch_form(202).await;
    assert!(game_html.contains(">Game</p>"), "{game_html}");
    assert!(game_html.contains("name=\"voteAverage\""), "{game_html}");
    assert!(game_html.contains(">Cover image</label>"), "{game_html}");
    assert!(!game_html.contains("name=\"runtime\""), "{game_html}");

    let comic_html = fetch_form(203).await;
    assert!(comic_html.contains(">Comic</p>"), "{comic_html}");
    assert!(comic_html.contains(">Series</label>"), "{comic_html}");
    assert!(comic_html.contains(">Issue number</label>"), "{comic_html}");
    assert!(comic_html.contains(">Cover date</label>"), "{comic_html}");
    assert!(!comic_html.contains("name=\"season\""), "{comic_html}");
    assert!(!comic_html.contains("name=\"runtime\""), "{comic_html}");
    assert!(!comic_html.contains("name=\"voteAverage\""), "{comic_html}");

    let anime_html = fetch_form(204).await;
    assert!(anime_html.contains(">Anime</p>"), "{anime_html}");
    assert!(anime_html.contains(">Series</label>"), "{anime_html}");
    assert!(anime_html.contains("name=\"season\""), "{anime_html}");
    assert!(anime_html.contains("name=\"runtime\""), "{anime_html}");

    let manga_html = fetch_form(205).await;
    assert!(manga_html.contains(">Manga</p>"), "{manga_html}");
    assert!(manga_html.contains("name=\"authors\""), "{manga_html}");
    assert!(
        manga_html.contains(">Chapter / volume</label>"),
        "{manga_html}"
    );
    assert!(!manga_html.contains("name=\"season\""), "{manga_html}");
    assert!(!manga_html.contains("name=\"runtime\""), "{manga_html}");
}

#[tokio::test]
async fn web_edit_item_htmx_saves_and_clears_media_metadata() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    insert_test_item(&database, 201, "m-1", "movie", "Blade Runner").await;
    insert_test_item(&database, 202, "g-1", "game", "Hades").await;
    insert_test_item(&database, 203, "c-1", "comic", "Saga #1").await;
    insert_test_item(&database, 205, "mg-1", "manga", "Black Swordsman").await;
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database);

    let post_form = |item_id: i64, form_body: &'static str| {
        let app = app.clone();
        async move {
            let response = app
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(format!("/watchlists/41/items/{item_id}"))
                        .header("hx-request", "true")
                        .header("content-type", "application/x-www-form-urlencoded")
                        .body(Body::from(form_body))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()["hx-reswap"], "none");
        }
    };

    post_form(
        103,
        "title=Dune&authors=Frank+Herbert%0ABrian+Herbert&voteAverage=9.2",
    )
    .await;
    let book = lists.item(41, 103).await.unwrap().unwrap();
    assert_eq!(
        book.authors.as_deref(),
        Some(&["Frank Herbert".to_owned(), "Brian Herbert".to_owned()][..])
    );
    assert_eq!(book.vote_average, Some(9.2));

    post_form(103, "title=Foundation&authors=Asimov%2C+Isaac").await;
    let comma_author_form = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/items/103/edit")
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let comma_author_html = body(comma_author_form).await;
    assert!(
        comma_author_html.contains(">Asimov, Isaac</textarea>"),
        "{comma_author_html}"
    );
    post_form(103, "title=Foundation+and+Empire&authors=Asimov%2C+Isaac").await;
    let preserved_book = lists.item(41, 103).await.unwrap().unwrap();
    assert_eq!(preserved_book.title, "Foundation and Empire");
    assert_eq!(
        preserved_book.authors.as_deref(),
        Some(&["Asimov, Isaac".to_owned()][..])
    );

    post_form(
        103,
        "title=Dune&authors=Frank+Herbert%0ABrian+Herbert&voteAverage=9.2",
    )
    .await;

    post_form(
        102,
        "title=Half+Loop&parentTitle=Severance&season=1&episode=2&runtime=55&voteAverage=8.7",
    )
    .await;
    let episode = lists.item(41, 102).await.unwrap().unwrap();
    assert_eq!(episode.parent_title.as_deref(), Some("Severance"));
    assert_eq!(episode.season, Some(1));
    assert_eq!(episode.episode.as_deref(), Some("2"));
    assert_eq!(episode.runtime, Some(55));
    assert_eq!(episode.vote_average, Some(8.7));

    post_form(201, "title=Blade+Runner&runtime=117&voteAverage=8.1").await;
    let movie = lists.item(41, 201).await.unwrap().unwrap();
    assert_eq!(movie.runtime, Some(117));
    assert_eq!(movie.vote_average, Some(8.1));

    post_form(202, "title=Hades&voteAverage=9.5").await;
    let game = lists.item(41, 202).await.unwrap().unwrap();
    assert_eq!(game.vote_average, Some(9.5));

    post_form(203, "title=Chapter+One&parentTitle=Saga&episode=1").await;
    let comic = lists.item(41, 203).await.unwrap().unwrap();
    assert_eq!(comic.parent_title.as_deref(), Some("Saga"));
    assert_eq!(comic.episode.as_deref(), Some("1"));

    post_form(
        205,
        "title=Black+Swordsman&parentTitle=Berserk&authors=Kentaro+Miura&episode=1",
    )
    .await;
    let manga = lists.item(41, 205).await.unwrap().unwrap();
    assert_eq!(
        manga.authors.as_deref(),
        Some(&["Kentaro Miura".to_owned()][..])
    );

    let detail = lists.detail(41).await.unwrap().unwrap();
    let timeline_html =
        janus_v2::TimelineView::new(&detail, &janus_v2::TimelineFilters::new("", false))
            .render_fragment("")
            .unwrap();
    assert!(
        timeline_html.contains("Frank Herbert, Brian Herbert"),
        "{timeline_html}"
    );
    assert!(timeline_html.contains("Kentaro Miura"), "{timeline_html}");
    assert!(timeline_html.contains("Severance"), "{timeline_html}");
    assert!(timeline_html.contains("S1 E2"), "{timeline_html}");
    assert!(timeline_html.contains("Issue #1"), "{timeline_html}");

    post_form(103, "title=Dune&authors=&voteAverage=").await;
    let cleared_book = lists.item(41, 103).await.unwrap().unwrap();
    assert_eq!(cleared_book.authors, None);
    assert_eq!(cleared_book.vote_average, None);

    post_form(
        102,
        "title=Half+Loop&parentTitle=&season=&episode=&runtime=&voteAverage=",
    )
    .await;
    let cleared_episode = lists.item(41, 102).await.unwrap().unwrap();
    assert_eq!(cleared_episode.parent_title, None);
    assert_eq!(cleared_episode.season, None);
    assert_eq!(cleared_episode.episode, None);
    assert_eq!(cleared_episode.runtime, None);
    assert_eq!(cleared_episode.vote_average, None);
}

#[tokio::test]
async fn web_edit_item_json_edits_and_clears_media_metadata() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database);

    let saved = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/102")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "parentTitle": "Severance",
                        "authors": ["Dan Erickson"],
                        "season": 2,
                        "episode": "3",
                        "runtime": 54,
                        "voteAverage": 8.7
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(saved.status(), StatusCode::OK);
    let item = lists.item(41, 102).await.unwrap().unwrap();
    assert_eq!(item.parent_title.as_deref(), Some("Severance"));
    assert_eq!(
        item.authors.as_deref(),
        Some(&["Dan Erickson".to_owned()][..])
    );
    assert_eq!(item.season, Some(2));
    assert_eq!(item.episode.as_deref(), Some("3"));
    assert_eq!(item.runtime, Some(54));
    assert_eq!(item.vote_average, Some(8.7));

    for invalid_payload in [
        json!({"authors": []}),
        json!({"season": -1}),
        json!({"runtime": 0}),
        json!({"voteAverage": 11.0}),
        json!({"parentTitle": ""}),
        json!({"episode": ""}),
    ] {
        let rejected = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/watchlists/41/items/102")
                    .header("content-type", "application/json")
                    .body(Body::from(invalid_payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            rejected.status(),
            StatusCode::BAD_REQUEST,
            "{invalid_payload}"
        );
    }

    let cleared = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/102")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "parentTitle": null,
                        "authors": null,
                        "season": null,
                        "episode": null,
                        "runtime": null,
                        "voteAverage": null
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cleared.status(), StatusCode::OK);
    let cleared_item = lists.item(41, 102).await.unwrap().unwrap();
    assert_eq!(cleared_item.parent_title, None);
    assert_eq!(cleared_item.authors, None);
    assert_eq!(cleared_item.season, None);
    assert_eq!(cleared_item.episode, None);
    assert_eq!(cleared_item.runtime, None);
    assert_eq!(cleared_item.vote_average, None);
}

#[tokio::test]
async fn mcp_edit_watchlist_items_edits_and_clears_media_metadata() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database);

    let session = mcp_session(&app, "edit-item-mcp-metadata").await;

    let listed = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            Some(&session),
        )
        .await,
    )
    .await;
    let properties = &listed["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "edit_watchlist_items")
        .unwrap()["inputSchema"]["properties"]["edits"]["items"]["properties"];
    assert_eq!(properties["parentTitle"]["type"], json!(["string", "null"]));
    assert_eq!(properties["authors"]["type"], json!(["array", "null"]));
    assert_eq!(properties["season"]["type"], json!(["integer", "null"]));
    assert_eq!(properties["episode"]["type"], json!(["string", "null"]));
    assert_eq!(properties["runtime"]["type"], json!(["integer", "null"]));
    assert_eq!(properties["voteAverage"]["type"], json!(["number", "null"]));

    let batch = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"edit_watchlist_items","arguments":{"edits":[
                {
                    "watchlistId": 41,
                    "watchlistItemId": 103,
                    "authors": ["Frank Herbert", "Neil Gaiman"],
                    "voteAverage": 9.1
                },
                {
                    "watchlistId": 41,
                    "watchlistItemId": 102,
                    "parentTitle": "Severance",
                    "season": 2,
                    "episode": "4",
                    "runtime": 52,
                    "voteAverage": 8.9
                },
                {
                    "watchlistId": 41,
                    "watchlistItemId": 103,
                    "authors": []
                },
                {
                    "watchlistId": 41,
                    "watchlistItemId": 102,
                    "season": -1
                },
                {
                    "watchlistId": 41,
                    "watchlistItemId": 102,
                    "runtime": 0
                },
                {
                    "watchlistId": 41,
                    "watchlistItemId": 102,
                    "voteAverage": 10.5
                }
            ]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let results = batch["structuredContent"]["results"].as_array().unwrap();
    assert_eq!(results[0]["code"], "edited");
    assert_eq!(results[1]["code"], "edited");
    assert_eq!(results[2]["code"], "validation_error");
    assert_eq!(results[3]["code"], "validation_error");
    assert_eq!(results[4]["code"], "validation_error");
    assert_eq!(results[5]["code"], "validation_error");

    let book = lists.item(41, 103).await.unwrap().unwrap();
    assert_eq!(
        book.authors.as_deref(),
        Some(&["Frank Herbert".to_owned(), "Neil Gaiman".to_owned()][..])
    );
    assert_eq!(book.vote_average, Some(9.1));

    let episode = lists.item(41, 102).await.unwrap().unwrap();
    assert_eq!(episode.parent_title.as_deref(), Some("Severance"));
    assert_eq!(episode.season, Some(2));
    assert_eq!(episode.episode.as_deref(), Some("4"));
    assert_eq!(episode.runtime, Some(52));
    assert_eq!(episode.vote_average, Some(8.9));

    let cleared = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"edit_watchlist_items","arguments":{"edits":[
                {
                    "watchlistId": 41,
                    "watchlistItemId": 103,
                    "authors": null,
                    "voteAverage": null
                },
                {
                    "watchlistId": 41,
                    "watchlistItemId": 102,
                    "parentTitle": null,
                    "season": null,
                    "episode": null,
                    "runtime": null,
                    "voteAverage": null
                }
            ]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let cleared_results = cleared["structuredContent"]["results"].as_array().unwrap();
    assert_eq!(cleared_results[0]["code"], "edited");
    assert_eq!(cleared_results[1]["code"], "edited");
    assert_eq!(lists.item(41, 103).await.unwrap().unwrap().authors, None);
    let cleared_ep = lists.item(41, 102).await.unwrap().unwrap();
    assert_eq!(cleared_ep.parent_title, None);
    assert_eq!(cleared_ep.season, None);
    assert_eq!(cleared_ep.episode, None);
    assert_eq!(cleared_ep.runtime, None);
    assert_eq!(cleared_ep.vote_average, None);

    for malformed in [
        json!({"edits": [{"watchlistId": 41, "watchlistItemId": 103, "authors": [123]}]}),
        json!({"edits": [{"watchlistId": 41, "watchlistItemId": 102, "season": 1.5}]}),
        json!({"edits": [{"watchlistId": 41, "watchlistItemId": 102, "runtime": "90"}]}),
        json!({"edits": [{"watchlistId": 41, "watchlistItemId": 102, "voteAverage": "8.5"}]}),
    ] {
        let rejected = result(
            rpc(
                &app,
                json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"edit_watchlist_items","arguments":malformed}}),
                Some(&session),
            )
            .await,
        )
        .await;
        assert_eq!(rejected["isError"], true, "{rejected}");
    }
}
