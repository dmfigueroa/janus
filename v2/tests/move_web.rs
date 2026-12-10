use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use janus_v2::Watchlists;
use serde_json::{Value, json};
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
            "janus-v2-move-web-{}-{}.db",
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
async fn move_dialog_excludes_source_and_parent_submit_moves_only_siblings() {
    let fixture = Fixture::v1();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = Watchlists(database.clone());
    let app = janus_v2::database_router(database);
    let route = "/watchlists/41/items/101/move-parent";

    let dialog = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(route)
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dialog.status(), StatusCode::OK);
    let html = body_text(dialog).await;
    assert!(html.contains("Move show"));
    assert!(html.contains("data-move-destination=\"ΟΣ\""));
    assert!(!html.contains("data-move-destination=\"Café"));
    assert!(!html.contains("<script>"));

    let rejected = app
        .clone()
        .oneshot(
            Request::post(route)
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("destinationWatchlistId=99"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rejected.status(), StatusCode::OK);
    assert!(
        body_text(rejected)
            .await
            .contains("Destination watchlist not found.")
    );
    assert!(lists.item(41, 101).await.unwrap().is_some());

    let moved = app
        .clone()
        .oneshot(
            Request::post(route)
                .header("hx-request", "true")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from("destinationWatchlistId=42"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(moved.status(), StatusCode::OK);
    assert_eq!(moved.headers()["hx-reswap"], "none");
    let trigger = moved.headers()["hx-trigger"].to_str().unwrap().to_owned();
    let html = body_text(moved).await;
    assert!(html.contains("hx-swap-oob=\"outerHTML\""), "{html}");
    let event: Value = serde_json::from_str(&trigger).unwrap();
    assert!(
        event["watchlist-item-moved"]["message"]
            .as_str()
            .unwrap()
            .contains("ΟΣ")
    );
    assert_eq!(event["watchlist-item-moved"]["affectedCount"], json!(2));
    for id in [101, 102] {
        assert!(lists.item(41, id).await.unwrap().is_none());
    }
    assert!(lists.item(41, 103).await.unwrap().is_some());
    let destination = lists.detail(42).await.unwrap().unwrap();
    let titles: Vec<_> = destination
        .items
        .iter()
        .map(|item| item.title.as_str())
        .collect();
    assert_eq!(titles, ["Opening <script>", "Second"]);

    let json_move = app
        .oneshot(
            Request::post("/watchlists/41/items/103/move")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"destinationWatchlistId":42}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(json_move.status(), StatusCode::OK);
    let outcome: Value = serde_json::from_str(&body_text(json_move).await).unwrap();
    assert_eq!(outcome["affectedCount"], json!(1));
    assert!(lists.item(41, 103).await.unwrap().is_none());
    let destination = lists.detail(42).await.unwrap().unwrap();
    assert!(destination.items.iter().any(|item| item.title == "Last"));
}
