use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use janus_v2::Watchlists;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{Value as Json, json};
use std::{
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};
use tower::ServiceExt;

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn v1() -> Self {
        let path = std::env::temp_dir().join(format!(
            "janus-v2-remove-web-{}-{}.db",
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

async fn body_text(response: axum::response::Response) -> String {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[tokio::test]
async fn detail_page_renders_media_specific_remove_actions_and_parent_visibility() {
    let fixture = Fixture::v1();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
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
    let app = janus_v2::database_router(database);

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let html = body_text(response).await;
    assert!(html.contains("/watchlists/41/items/101/menu?query=&amp;unwatched=true"));
    assert!(html.contains("/watchlists/41/items/109/menu?query=&amp;unwatched=true"));
    assert!(html.contains("/watchlists/41/items/103/menu?query=&amp;unwatched=true"));
    assert!(!html.contains("/watchlists/41/items/101/remove\""));
    assert!(html.contains("id=\"item-remove-dialog\""));

    // Episode 101 has parent_id "show-1"
    let episode_menu = body_text(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/watchlists/41/items/101/menu")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(episode_menu.contains("/watchlists/41/items/101/remove\""));
    assert!(episode_menu.contains("Remove episode"));
    assert!(episode_menu.contains("/watchlists/41/items/101/remove-parent\""));
    assert!(episode_menu.contains("Remove show"));
    assert!(episode_menu.contains("Move show"));

    // Comic 109 has parent_id "vol-1"
    let comic_menu = body_text(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/watchlists/41/items/109/menu")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(comic_menu.contains("Remove issue"));
    assert!(comic_menu.contains("Remove volume"));
    assert!(comic_menu.contains("Move volume"));

    // Book 103 has no parent_id
    let book_menu = body_text(
        app.oneshot(
            Request::builder()
                .uri("/watchlists/41/items/103/menu")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(book_menu.contains("/watchlists/41/items/103/remove\""));
    assert!(book_menu.contains("Remove item"));
    assert!(!book_menu.contains("/watchlists/41/items/103/remove-parent\""));
    assert!(!book_menu.contains("/watchlists/41/items/103/move-parent\""));
}

#[tokio::test]
async fn remove_item_web_endpoints_negotiate_htmx_html_json_and_missing_item() {
    let fixture = Fixture::v1();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = Watchlists(database.clone());
    let app = janus_v2::database_router(database);

    let dialog_response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/items/101/remove")
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dialog_response.status(), StatusCode::OK);
    let html = body_text(dialog_response).await;
    assert!(html.contains("Remove episode?"));
    assert!(!html.contains("<script>"));
    assert!(
        html.contains("<strong>Opening &#60;script&#62;</strong>")
            || html.contains("<strong>Opening &lt;script&gt;</strong>"),
        "unexpected escaped title HTML: {html}"
    );
    assert!(html.contains("autofocus"));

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
    let missing_body: Json = serde_json::from_str(&body_text(missing_json).await).unwrap();
    assert_eq!(missing_body["code"], json!("not_found"));

    // HTMX submit returns 204 + HX-Trigger and deletes item 101.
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
    assert_eq!(htmx_submit.status(), StatusCode::OK);
    assert_eq!(htmx_submit.headers()["hx-reswap"], "none");
    let trigger: Json = serde_json::from_str(
        htmx_submit
            .headers()
            .get("hx-trigger")
            .unwrap()
            .to_str()
            .unwrap(),
    )
    .unwrap();
    assert!(
        body_text(htmx_submit)
            .await
            .contains("Removed item from watchlist.")
    );
    assert_eq!(
        trigger["watchlist-item-removed"]["message"],
        json!("Removed item from watchlist.")
    );
    assert_eq!(trigger["watchlist-item-removed"]["removedCount"], json!(1));
    assert!(lists.item(41, 101).await.unwrap().is_none());

    // JSON stale repeat succeeds with removedCount 0.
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
    assert_eq!(json_repeat.status(), StatusCode::OK);
    let repeat_body: Json = serde_json::from_str(&body_text(json_repeat).await).unwrap();
    assert_eq!(repeat_body["success"], json!(true));
    assert_eq!(repeat_body["removedCount"], json!(0));

    // Plain HTML submit returns 303 See Other.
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
    assert_eq!(
        html_submit.headers().get("location").unwrap(),
        "/watchlists/41"
    );
    assert!(lists.item(41, 102).await.unwrap().is_none());
}

#[tokio::test]
async fn remove_parent_web_endpoints_render_preview_validate_and_remove_group() {
    let fixture = Fixture::v1();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = Watchlists(database.clone());
    let app = janus_v2::database_router(database);

    // Non-parent item 103 rejects parent dialog with 400.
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

    // Parent dialog renders exact count and watched count.
    let dialog_response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/41/items/101/remove-parent")
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dialog_response.status(), StatusCode::OK);
    let html = body_text(dialog_response).await;
    assert!(html.contains("Remove show?"));
    assert!(html.contains("This will remove 2 items from A Show, including 1 watched."));
    assert!(html.contains("name=\"parentId\" value=\"show-1\""));

    // Blank parentId is rejected on POST.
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

    // Valid HTMX parent removal deletes both items of show-1 and preserves item 103.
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
    assert_eq!(submit.status(), StatusCode::OK);
    assert_eq!(submit.headers()["hx-reswap"], "none");
    let trigger: Json = serde_json::from_str(
        submit
            .headers()
            .get("hx-trigger")
            .unwrap()
            .to_str()
            .unwrap(),
    )
    .unwrap();
    assert!(
        body_text(submit)
            .await
            .contains("Removed 2 items from watchlist.")
    );
    assert_eq!(
        trigger["watchlist-item-removed"]["message"],
        json!("Removed 2 items from watchlist.")
    );
    assert_eq!(trigger["watchlist-item-removed"]["removedCount"], json!(2));

    let remaining = lists.detail(41).await.unwrap().unwrap();
    assert_eq!(
        remaining
            .items
            .iter()
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        vec![103]
    );

    // JSON parent removal on empty/missing parent returns 0 removed cleanly.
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
    assert_eq!(repeat_json.status(), StatusCode::OK);
    let repeat_body: Json = serde_json::from_str(&body_text(repeat_json).await).unwrap();
    assert_eq!(repeat_body["removedCount"], json!(0));
    assert_eq!(
        repeat_body["message"],
        json!("Removed 0 items from watchlist.")
    );
}
