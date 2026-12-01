use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use janus_v2::Watchlists;
use sea_orm::{ConnectionTrait, DbBackend, Statement, Value};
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
            "janus-v2-lineups-web-{}-{}.db",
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
        for suffix in ["-wal", "-shm"] {
            let mut sidecar = self.0.as_os_str().to_os_string();
            sidecar.push(suffix);
            let _ = std::fs::remove_file(sidecar);
        }
    }
}

async fn execute(lists: &Watchlists, sql: &str, values: Vec<Value>) {
    lists
        .0
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            sql,
            values,
        ))
        .await
        .unwrap();
}

async fn text(response: axum::response::Response) -> String {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

async fn seed_seven_watchlists(lists: &Watchlists) {
    execute(lists, "DELETE FROM lineup_watchlists", vec![]).await;
    execute(lists, "DELETE FROM lineups", vec![]).await;
    execute(lists, "DELETE FROM watchlist_items", vec![]).await;
    execute(lists, "DELETE FROM watchlists", vec![]).await;

    for index in 1..=7_i64 {
        let timestamp = format!("2024-01-0{index} 00:00:00");
        execute(
            lists,
            "INSERT INTO watchlists(id, name, item_order_mode, created_at, last_watched_at) \
             VALUES(?, ?, 'release', ?, ?)",
            vec![
                index.into(),
                format!("Movie List {index}").into(),
                timestamp.clone().into(),
                timestamp.into(),
            ],
        )
        .await;
        let (media_type, parent_title, season, episode) = if index == 4 {
            ("episode", Some("Clone Wars"), Some(1_i64), Some("2"))
        } else {
            ("movie", None, None, None)
        };
        execute(
            lists,
            "INSERT INTO watchlist_items(id, watchlist_id, tmdb_id, source, media_type, title, parent_title, season, episode, is_watched, added_at) \
             VALUES(?, ?, ?, 'tmdb', ?, ?, ?, ?, ?, 0, '2024-01-01 00:00:00')",
            vec![
                (index * 100).into(),
                index.into(),
                format!("ext-{index}").into(),
                media_type.into(),
                format!("Feature {index}").into(),
                parent_title.map(str::to_owned).into(),
                season.into(),
                episode.map(str::to_owned).into(),
            ],
        )
        .await;
    }

    execute(
        lists,
        "INSERT INTO watchlists(id, name, item_order_mode, created_at, paused_at) \
         VALUES (8, 'Paused List', 'release', '2024-01-01 00:00:00', '2024-02-01 00:00:00'), \
                (9, 'Empty List', 'release', '2024-01-01 00:00:00', NULL)",
        vec![],
    )
    .await;
    execute(
        lists,
        "INSERT INTO watchlist_items(id, watchlist_id, tmdb_id, source, media_type, title, is_watched, added_at) \
         VALUES(800, 8, 'ext-8', 'tmdb', 'movie', 'Paused Feature', 0, '2024-01-01 00:00:00')",
        vec![],
    )
    .await;

    execute(
        lists,
        "INSERT INTO lineups(id, kind, system_key, name, enabled, rank) VALUES \
         (1, 'system', 'movie', 'Movies', 1, 1), \
         (2, 'system', 'television', 'TV', 1, 2), \
         (3, 'system', 'game', 'Games', 1, 3), \
         (4, 'system', 'book', 'Books', 1, 4), \
         (5, 'system', 'comic', 'Comics', 1, 5), \
         (20, 'custom', NULL, 'Weekend Binge', 1, 0), \
         (21, 'custom', NULL, 'Hidden Custom', 0, 6)",
        vec![],
    )
    .await;
    for watchlist_id in 1..=9_i64 {
        execute(
            lists,
            "INSERT INTO lineup_watchlists(lineup_id, watchlist_id) VALUES(20, ?)",
            vec![watchlist_id.into()],
        )
        .await;
    }
    execute(
        lists,
        "INSERT INTO lineup_watchlists(lineup_id, watchlist_id) VALUES(21, 1)",
        vec![],
    )
    .await;
}

#[tokio::test]
async fn watch_now_renders_ordered_lineups_featured_chips_view_all_and_unique_menu_ids() {
    let fixture = Fixture::v1();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = Watchlists(database.clone());
    seed_seven_watchlists(&lists).await;

    let app = janus_v2::database_router(database);
    let response = app
        .oneshot(Request::builder().uri("/v2").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let html = text(response).await;

    let weekend_pos = html
        .find("href=\"/v2/rotations/custom/20\"")
        .expect("custom lineup heading link");
    let movies_pos = html
        .find("<h2 class=\"lineup-heading\">Movies</h2>")
        .expect("Movies system heading");
    let tv_pos = html
        .find("<h2 class=\"lineup-heading\">TV</h2>")
        .expect("TV system heading");
    assert!(weekend_pos < movies_pos && movies_pos < tv_pos, "{html}");

    assert!(!html.contains("Hidden Custom"), "disabled lineup hidden");
    assert!(!html.contains(">Games<"), "empty system lineup hidden");
    assert!(!html.contains("Paused Feature"), "paused list excluded");
    assert!(!html.contains("Empty List"), "empty list excluded");

    assert!(html.contains("Coming up after these"), "{html}");
    assert!(html.contains("Clone Wars • S1:E2"), "{html}");
    assert!(html.contains("Feature 5"), "{html}");
    assert!(html.contains("Feature 6"), "{html}");
    assert!(html.contains(">View all<"), "{html}");

    assert!(
        html.contains("id=\"card-menu-1-watch-now-custom-20\""),
        "{html}"
    );
    assert!(
        html.contains("id=\"card-menu-1-watch-now-system-movie\""),
        "{html}"
    );
}

#[tokio::test]
async fn custom_lineup_detail_renders_all_eligible_and_rejects_invalid_or_system_ids() {
    let fixture = Fixture::v1();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = Watchlists(database.clone());
    seed_seven_watchlists(&lists).await;
    execute(
        &lists,
        "INSERT INTO lineups(id, kind, system_key, name, enabled, rank) \
         VALUES (22, 'custom', NULL, 'Empty Custom', 1, 7)",
        vec![],
    )
    .await;

    let app = janus_v2::database_router(database);
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v2/rotations/custom/20")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let html = text(response).await;
    assert!(html.contains("<h1 class=\"home-title\">Weekend Binge</h1>"));
    assert!(html.contains("Feature 1"));
    assert!(html.contains("Feature 7"));
    assert!(!html.contains("Paused Feature"));
    assert!(!html.contains("aria-current=\"page\""), "{html}");

    // Disabled custom lineup remains directly viewable by route like v1.
    let disabled = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v2/rotations/custom/21")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(disabled.status(), StatusCode::OK);
    assert!(text(disabled).await.contains("Hidden Custom"));

    let empty = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v2/rotations/custom/22")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(empty.status(), StatusCode::OK);
    assert!(
        text(empty)
            .await
            .contains("No eligible watchlists in this lineup.")
    );

    for bad_path in [
        "/v2/rotations/custom/1",
        "/v2/rotations/custom/0",
        "/v2/rotations/custom/-5",
        "/v2/rotations/custom/abc",
        "/v2/rotations/custom/99999",
    ] {
        let missing = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(bad_path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND, "{bad_path}");
    }
}

#[tokio::test]
async fn custom_lineup_card_rotation_and_undo_refresh_lineup_detail_and_redirect_non_htmx() {
    let fixture = Fixture::v1();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = Watchlists(database.clone());
    seed_seven_watchlists(&lists).await;

    let app = janus_v2::database_router(database);
    let rotated = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/1/rotate")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("hx-request", "true")
                .body(Body::from(
                    "surface=lineup&lineupId=20&itemId=100&action=skip",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rotated.status(), StatusCode::OK);
    let html = text(rotated).await;
    assert!(html.contains("id=\"lineup-detail\""), "{html}");
    assert!(html.contains("hx-target=\"#lineup-detail\""), "{html}");
    assert!(html.contains("name=\"lineupId\" value=\"20\""), "{html}");
    let feature_two = html.find("Feature 2").unwrap();
    let feature_one = html.find("Feature 1").unwrap();
    assert!(feature_two < feature_one, "skipped list moved to back");

    let redirect = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v2/watchlists/2/pause")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("accept", "text/html")
                .body(Body::from("surface=lineup&lineupId=20"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(redirect.status(), StatusCode::SEE_OTHER);
    assert_eq!(redirect.headers()["location"], "/v2/rotations/custom/20");
}
