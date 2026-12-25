use crate::common::seeded_memory_db;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use janus_v2::Watchlists;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{Value as Json, json};
use tower::ServiceExt;

async fn body_text(response: axum::response::Response) -> String {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[tokio::test]
async fn remove_item_web_endpoints_and_media_menus() {
    let database = seeded_memory_db().await;
    database
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "INSERT INTO watchlist_items \
             (id, watchlist_id, tmdb_id, source, media_type, title, parent_id, parent_title, season, episode, release_date, custom_rank, is_watched, added_at) \
             VALUES (109, 41, 'comic-1', 'comicvine', 'comic', 'Issue One', 'vol-1', 'Saga', NULL, '1', '2020-03-01', 4, 0, '2020-01-01 12:34:00')",
            vec![],
        ))
        .await
        .unwrap();
    let lists = Watchlists(database.clone());
    let app = janus_v2::database_router(database);

    let episode_menu = body_text(
        app.clone()
            .oneshot(Request::builder().uri("/watchlists/41/items/101/menu").body(Body::empty()).unwrap())
            .await
            .unwrap(),
    )
    .await;
    assert!(
        episode_menu.contains("Remove episode")
            && episode_menu.contains("Remove show")
            && episode_menu.contains("Move show")
    );
    let comic_menu = body_text(
        app.clone()
            .oneshot(Request::builder().uri("/watchlists/41/items/109/menu").body(Body::empty()).unwrap())
            .await
            .unwrap(),
    )
    .await;
    assert!(
        comic_menu.contains("Remove issue")
            && comic_menu.contains("Remove volume")
            && comic_menu.contains("Move volume")
    );
    let book_menu = body_text(
        app.clone()
            .oneshot(Request::builder().uri("/watchlists/41/items/103/menu").body(Body::empty()).unwrap())
            .await
            .unwrap(),
    )
    .await;
    assert!(
        book_menu.contains("Remove item") && !book_menu.contains("remove-parent") && !book_menu.contains("move-parent")
    );

    let dialog_html = body_text(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/watchlists/41/items/101/remove")
                    .header("hx-request", "true")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(
        dialog_html.contains("Remove episode?")
            && !dialog_html.contains("<script>")
            && dialog_html.contains("autofocus")
    );

    let missing_json = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/items/9999/remove")
                .header("accept", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_json.status(), StatusCode::NOT_FOUND);

    let htmx_submit = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/101/remove")
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(htmx_submit.headers()["hx-reswap"], "none");
    assert!(lists.item(41, 101).await.unwrap().is_none());

    let json_repeat = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/101/remove")
                .header("accept", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let repeat_body: Json = serde_json::from_str(&body_text(json_repeat).await).unwrap();
    assert_eq!(repeat_body["removedCount"], json!(0));

    let html_submit = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/102/remove")
                .header("accept", "text/html")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(html_submit.status(), StatusCode::SEE_OTHER);
    assert_eq!(html_submit.headers()["location"], "/watchlists/41");
    assert!(lists.item(41, 102).await.unwrap().is_none());
}

#[tokio::test]
async fn remove_parent_web_endpoints_render_preview_validate_and_remove_group() {
    let database = seeded_memory_db().await;
    let lists = Watchlists(database.clone());
    let app = janus_v2::database_router(database);

    let non_parent = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/items/103/remove-parent")
                .header("accept", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(non_parent.status(), StatusCode::BAD_REQUEST);

    let html = body_text(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/watchlists/41/items/101/remove-parent")
                    .header("hx-request", "true")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(
        html.contains("Remove show?") && html.contains("This will remove 2 items from A Show, including 1 watched.")
    );

    let blank_parent = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/101/remove-parent")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("accept", "application/json")
                .body(Body::from("parentId="))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(blank_parent.status(), StatusCode::BAD_REQUEST);

    let submit = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/101/remove-parent")
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("parentId=show-1"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(submit.headers()["hx-reswap"], "none");
    let trigger: Json = serde_json::from_str(submit.headers()["hx-trigger"].to_str().unwrap()).unwrap();
    assert_eq!(trigger["watchlist-item-removed"]["removedCount"], json!(2));
    assert_eq!(
        lists.detail(41).await.unwrap().unwrap().items.iter().map(|item| item.id).collect::<Vec<_>>(),
        vec![103]
    );

    let repeat_json = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/41/items/101/remove-parent")
                .header("accept", "application/json")
                .header("content-type", "application/json")
                .body(Body::from(json!({ "parentId": "show-1" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let repeat_body: Json = serde_json::from_str(&body_text(repeat_json).await).unwrap();
    assert_eq!(repeat_body["removedCount"], json!(0));
}
