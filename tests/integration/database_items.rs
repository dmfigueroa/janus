use crate::common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{
    body, install_reject_item_title_trigger, mcp_session, result, rpc, schema_snapshot, seeded_memory_db,
    set_release_mode,
};
use serde_json::{Value, json};
use tower::ServiceExt;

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
async fn web_edit_item_htmx_form_save_and_media_metadata() {
    let database = seeded_memory_db().await;
    let schema_before = schema_snapshot(&database).await;
    insert_test_item(&database, 201, "m-1", "movie", "Blade Runner").await;
    insert_test_item(&database, 202, "g-1", "game", "Hades").await;
    insert_test_item(&database, 203, "c-1", "comic", "Saga #1").await;
    insert_test_item(&database, 204, "a-1", "anime", "Asteroid Blues").await;
    insert_test_item(&database, 205, "mg-1", "manga", "Black Swordsman").await;
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database.clone());

    let edit_form = app
        .clone()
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
    assert!(form_html.contains("id=\"item-edit-form\"") && form_html.contains("value=\"Second\""));
    assert!(form_html.contains("src=\"https://image.tmdb.org/t/p/w500/poster.jpg\""));
    assert!(form_html.contains("referrerpolicy=\"no-referrer\""));

    let edit_form_json = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/items/102/edit")
                .header("accept", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(edit_form_json.headers()["vary"], "HX-Request, Accept");
    assert_eq!(serde_json::from_str::<Value>(&body(edit_form_json).await).unwrap()["mediaType"], "episode");

    for (item_id, expected_marker) in [
        (102, "name=\"season\""),
        (103, "name=\"authors\""),
        (201, ">Movie</p>"),
        (202, ">Game</p>"),
        (203, ">Issue number</label>"),
        (204, ">Anime</p>"),
        (205, ">Chapter / volume</label>"),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/watchlists/41/items/{item_id}/edit"))
                    .header("hx-request", "true")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(body(response).await.contains(expected_marker), "item {item_id}");
    }

    let before_detail = lists.detail(41).await.unwrap().unwrap();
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
    assert_eq!(htmx_saved.headers()["hx-reswap"], "none");
    let trigger: Value = serde_json::from_str(htmx_saved.headers()["hx-trigger"].to_str().unwrap()).unwrap();
    assert_eq!(trigger["watchlist-item-saved"]["watchlistItemId"], 101);
    let after_detail = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(after_detail.watchlist.watchlist.updated_at, before_detail.watchlist.watchlist.updated_at);
    assert_eq!(after_detail.watchlist.stats.next_unwatched.as_ref().unwrap().title, "Trimmed From V2");
    assert_eq!(after_detail.watchlist.stats.cover_image.as_deref(), Some("https://images.example.com/v2-edited.jpg"));

    let prg_clear = app
        .clone()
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

    let json_partial = app
        .clone()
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
    let after_103 = lists.item(41, 103).await.unwrap().unwrap();
    assert_eq!(after_103.title, "Renamed Book");
    assert_eq!(after_103.poster_path.as_deref(), Some("https://images.example/poster.jpg"));

    for (item_id, form_body) in [
        (103, "title=Dune&authors=Frank+Herbert%0ABrian+Herbert&voteAverage=9.2"),
        (102, "title=Half+Loop&parentTitle=Severance&season=1&episode=2&runtime=55&voteAverage=8.7"),
        (201, "title=Blade+Runner&runtime=117&voteAverage=8.1"),
        (202, "title=Hades&voteAverage=9.5"),
        (203, "title=Chapter+One&parentTitle=Saga&episode=1"),
        (205, "title=Black+Swordsman&parentTitle=Berserk&authors=Kentaro+Miura&episode=1"),
    ] {
        let saved = app
            .clone()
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
        assert_eq!(saved.status(), StatusCode::OK);
    }
    let detail = lists.detail(41).await.unwrap().unwrap();
    let timeline_html =
        janus_v2::TimelineView::new(&detail, &janus_v2::TimelineFilters::new("", false)).render_fragment("").unwrap();
    for expected in ["Frank Herbert, Brian Herbert", "Kentaro Miura", "Severance", "S1 E2", "Issue #1"] {
        assert!(timeline_html.contains(expected), "{expected} missing");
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
    assert_eq!(cleared_item.season, None);
    assert_eq!(cleared_item.vote_average, None);
    assert_eq!(schema_before, schema_snapshot(&database).await);
}

#[tokio::test]
async fn web_edit_item_validation_and_database_failure() {
    let database = seeded_memory_db().await;
    let app = janus_v2::database_router(database.clone());

    let missing_form = app
        .clone()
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

    let invalid_htmx = app
        .clone()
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
    let invalid_html = body(invalid_htmx).await;
    assert!(invalid_html.contains("Release date must be a valid calendar date."));
    assert!(invalid_html.contains("value=\"Draft Title\""));
    assert!(!invalid_html.contains("src=\"http://invalid.example/p.jpg\""));

    for invalid_payload in [
        json!({"releaseDate": ""}),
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
        assert_eq!(rejected.status(), StatusCode::BAD_REQUEST, "{invalid_payload}");
    }

    install_reject_item_title_trigger(&database).await;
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
    let db_error_html = body(db_error).await;
    assert!(db_error_html.contains("Failed to save changes. Please try again."));
    assert!(db_error_html.contains("value=\"Will Abort\""));
}

#[tokio::test]
async fn release_order_edit_updates_order_token_next_unwatched_cover() {
    let database = seeded_memory_db().await;
    set_release_mode(&database, 41, false).await;
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database);

    let before = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(before.items.iter().map(|item| item.id).collect::<Vec<_>>(), vec![101, 102, 103]);
    assert_eq!(before.watchlist.stats.next_unwatched.as_ref().unwrap().id, 101);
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
    assert_eq!(after.items.iter().map(|item| item.id).collect::<Vec<_>>(), vec![103, 101, 102]);
    assert_ne!(after.order_token, token_before);
    assert_eq!(after.watchlist.stats.next_unwatched.as_ref().unwrap().id, 103);
    assert_eq!(after.watchlist.stats.cover_image.as_deref(), Some("/earliest-cover.jpg"));
}

#[tokio::test]
async fn mcp_edit_watchlist_items_batch_outcomes_and_error_isolation() {
    let database = seeded_memory_db().await;
    let lists = janus_v2::Watchlists(database.clone());
    let app = janus_v2::database_router(database.clone());
    let session = mcp_session(&app, "edit-item-mcp-batch").await;

    for malformed in [
        json!({"edits": []}),
        json!({"edits": [{"watchlistId": 41, "watchlistItemId": 101, "title": null}]}),
        json!({"edits": [{"watchlistId": "41", "watchlistItemId": 101, "title": "Bad"}]}),
        json!({"edits": [{"watchlistId": 41, "watchlistItemId": 103, "authors": [123]}]}),
        json!({"edits": [{"watchlistId": 41, "watchlistItemId": 102, "season": 1.5}]}),
    ] {
        let rejected = result(
            rpc(
                &app,
                json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"edit_watchlist_items","arguments":malformed}}),
                Some(&session),
            )
            .await,
        )
        .await;
        assert_eq!(rejected["isError"], true, "{rejected}");
    }

    let batch = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"edit_watchlist_items","arguments":{"edits":[
                {"watchlistId": 41, "watchlistItemId": 101, "title": "  Edited via MCP  ", "releaseDate": "2025-02-03", "posterImage": "https://images.example.com/edited.jpg"},
                {"watchlistId": 41, "watchlistItemId": 999999, "title": "Missing", "releaseDate": null, "posterImage": null},
                {"watchlistId": 41, "watchlistItemId": 101, "title": "   "},
                {"watchlistId": 41, "watchlistItemId": 101, "posterImage": "http://insecure.example.com/poster.jpg"},
                {"watchlistId": 41, "watchlistItemId": 101, "releaseDate": ""},
                {"watchlistId": 41, "watchlistItemId": 101},
                {"watchlistId": 41, "watchlistItemId": 103, "authors": ["Frank Herbert", "Neil Gaiman"], "voteAverage": 9.1},
                {"watchlistId": 41, "watchlistItemId": 102, "parentTitle": "Severance", "season": 2, "episode": "4", "runtime": 52, "voteAverage": 8.9},
                {"watchlistId": 41, "watchlistItemId": 103, "authors": []}
            ]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let results = batch["structuredContent"]["results"].as_array().unwrap();
    assert_eq!(results[0]["code"], "edited");
    assert_eq!(results[1]["code"], "not_found");
    assert_eq!(results[2]["code"], "validation_error");
    assert_eq!(results[3]["code"], "validation_error");
    assert_eq!(results[4]["code"], "validation_error");
    assert_eq!(results[5]["message"], "No fields to update.");
    assert_eq!(results[6]["code"], "edited");
    assert_eq!(results[7]["code"], "edited");
    assert_eq!(results[8]["code"], "validation_error");
    assert_eq!(lists.item(41, 101).await.unwrap().unwrap().title, "Edited via MCP");
    assert_eq!(lists.item(41, 102).await.unwrap().unwrap().parent_title.as_deref(), Some("Severance"));

    install_reject_item_title_trigger(&database).await;
    let isolated = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"edit_watchlist_items","arguments":{"edits":[
                {"watchlistId": 41, "watchlistItemId": 101, "title": "Aborted"},
                {"watchlistId": 41, "watchlistItemId": 103, "title": "Survives"}
            ]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let isolated_results = isolated["structuredContent"]["results"].as_array().unwrap();
    assert_eq!(isolated_results[0]["code"], "internal_error");
    assert_eq!(isolated_results[1]["code"], "edited");
    assert_eq!(lists.item(41, 103).await.unwrap().unwrap().title, "Survives");
}
