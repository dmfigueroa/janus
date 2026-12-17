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
    fn empty() -> Self {
        Self(std::env::temp_dir().join(format!(
            "janus-v2-lineups-web-{}-{}.db",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )))
    }

    fn v1() -> Self {
        let fixture = Self::empty();
        let status = Command::new(std::env::var("JANUS_TEST_NODE").unwrap_or("node".into()))
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/create_v1_fixture.cjs"
            ))
            .arg(&fixture.0)
            .status()
            .unwrap();
        assert!(status.success(), "v1 fixture creation failed");
        fixture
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

fn undo_form(html: &str) -> String {
    let start = html.find("notification-action-form").expect("undo form");
    let form = &html[start..];
    [
        "surface",
        "lineupId",
        "query",
        "cursor",
        "itemId",
        "action",
        "previousPosition",
        "appliedPosition",
    ]
    .map(|name| {
        let marker = format!("name=\"{name}\" value=\"");
        let value_start = form.find(&marker).expect("undo field") + marker.len();
        let value_end = value_start + form[value_start..].find('"').unwrap();
        format!("{name}={}", form[value_start..value_end].replace(' ', "+"))
    })
    .join("&")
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
    let html = watch_now_page(&app, "/").await;

    let weekend_pos = html
        .find("data-watch-now-pick=\"custom-20\"")
        .expect("custom lineup picker link");
    let movies_pos = html
        .find("data-watch-now-pick=\"system-movie\"")
        .expect("Movies picker link");
    let tv_pos = html
        .find("data-watch-now-pick=\"system-television\"")
        .expect("TV picker link");
    assert!(weekend_pos < movies_pos && movies_pos < tv_pos, "{html}");

    assert!(html.contains("Find a lineup"), "{html}");
    assert!(html.contains("hx-get=\"/?lineup=system-movie\""), "{html}");
    assert!(html.contains("hx-push-url=\"true\""), "{html}");
    assert!(!html.contains("data-watch-now-stage"), "{html}");
    assert!(!html.contains("Hidden Custom"), "disabled lineup hidden");
    assert!(!html.contains(">Games<"), "empty system lineup hidden");
    assert!(!html.contains("Paused Feature"), "paused list excluded");
    assert!(!html.contains("Empty List"), "empty list excluded");

    let html = watch_now_page(&app, "/?lineup=custom-20").await;
    assert!(html.contains("href=\"/rotations/custom/20\""), "{html}");
    assert_eq!(
        html.matches("class=\"watchlist-card watch-now-choice\"")
            .count(),
        3
    );
    assert_eq!(html.matches("value=\"watched\"").count(), 3);
    assert_eq!(html.matches("value=\"skip\"").count(), 3);
    for id in 1..=3 {
        assert!(
            html.contains(&format!("href=\"/watchlists/{id}\"")),
            "{html}"
        );
    }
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
        !html.contains("id=\"card-menu-1-watch-now-system-movie\""),
        "only active lineup stage is rendered"
    );
}

#[tokio::test]
async fn watch_now_honors_lineup_query_htmx_navigation_and_rotation() {
    let fixture = Fixture::v1();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = Watchlists(database.clone());
    seed_seven_watchlists(&lists).await;

    let app = janus_v2::database_router(database);
    let selected_fragment = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/?lineup=system-movie")
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(selected_fragment.status(), StatusCode::OK);
    let html = text(selected_fragment).await;
    assert!(!html.contains("<!doctype html>"), "HTMX returns fragment");
    assert!(html.contains("data-watch-now-back"), "{html}");
    assert!(
        html.contains("data-watch-now-stage=\"system-movie\""),
        "{html}"
    );
    assert!(
        html.contains("id=\"card-menu-1-watch-now-system-movie\""),
        "{html}"
    );
    assert!(!html.contains("data-watch-now-pick"), "{html}");

    let back_to_picker = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/")
                .header("hx-request", "true")
                .header(
                    "hx-current-url",
                    "http://localhost:3001/?lineup=system-movie",
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(back_to_picker.status(), StatusCode::OK);
    let back_html = text(back_to_picker).await;
    assert!(back_html.contains("data-watch-now-pick"), "{back_html}");

    let deleted_refresh = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/")
                .header("hx-request", "true")
                .header("hx-trigger", "watch-now-refresh")
                .header(
                    "hx-current-url",
                    "http://localhost:3001/?lineup=system-movie",
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(deleted_refresh.status(), StatusCode::OK);
    let refresh_html = text(deleted_refresh).await;
    assert!(
        refresh_html.contains("data-watch-now-stage=\"system-movie\""),
        "{refresh_html}"
    );

    let rotated = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/1/rotate")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("hx-request", "true")
                .header(
                    "hx-current-url",
                    "http://localhost:3001/?lineup=system-movie",
                )
                .body(Body::from("surface=watch-now&itemId=100&action=skip"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rotated.status(), StatusCode::OK);
    let rotated_html = text(rotated).await;
    assert!(
        rotated_html.contains("data-watch-now-stage=\"system-movie\""),
        "{rotated_html}"
    );
    assert!(
        rotated_html.contains("moved to back of rotation"),
        "{rotated_html}"
    );
}

#[tokio::test]
async fn watch_now_watched_rotation_names_the_offered_item() {
    let fixture = Fixture::v1();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = Watchlists(database.clone());
    seed_seven_watchlists(&lists).await;

    let rotated = janus_v2::database_router(database)
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/4/rotate")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("hx-request", "true")
                .header(
                    "hx-current-url",
                    "http://localhost:3001/?lineup=system-television",
                )
                .body(Body::from("surface=watch-now&itemId=400&action=watched"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rotated.status(), StatusCode::OK);
    let html = text(rotated).await;
    assert!(html.contains("Marked S1:E2 • Feature 4 watched"), "{html}");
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
                .uri("/rotations/custom/20")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let html = text(response).await;
    assert!(html.contains("<h1 class=\"home-title\" dir=\"auto\">Weekend Binge</h1>"));
    assert!(html.contains("Feature 1"));
    assert!(html.contains("Feature 7"));
    assert!(!html.contains("Paused Feature"));
    assert!(!html.contains("aria-current=\"page\""), "{html}");

    let disabled = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/rotations/custom/21")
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
                .uri("/rotations/custom/22")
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
        "/rotations/custom/1",
        "/rotations/custom/0",
        "/rotations/custom/-5",
        "/rotations/custom/abc",
        "/rotations/custom/99999",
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
                .uri("/watchlists/1/rotate")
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
    assert!(html.contains("Feature 2"), "{html}");
    assert!(
        !html.contains("Feature 1"),
        "skipped list cools down: {html}"
    );

    let undone = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/1/undo")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("hx-request", "true")
                .body(Body::from(undo_form(&html)))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(undone.status(), StatusCode::OK);
    let undone_html = text(undone).await;
    assert!(
        undone_html.contains("id=\"lineup-detail\""),
        "{undone_html}"
    );
    let feature_one = undone_html.find("Feature 1").unwrap();
    let feature_two = undone_html.find("Feature 2").unwrap();
    assert!(feature_one < feature_two, "undo restores the old place");

    let redirect = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/2/pause")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("accept", "text/html")
                .body(Body::from("surface=lineup&lineupId=20"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(redirect.status(), StatusCode::SEE_OTHER);
    assert_eq!(redirect.headers()["location"], "/rotations/custom/20");
}

#[tokio::test]
async fn watch_now_links_to_manage_lineups_and_custom_detail_offers_edit_lineup() {
    let fixture = Fixture::v1();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = Watchlists(database.clone());
    seed_seven_watchlists(&lists).await;
    let app = janus_v2::database_router(database);

    let watch_now = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(watch_now.status(), StatusCode::OK);
    let watch_now_html = text(watch_now).await;
    assert!(
        watch_now_html.contains("href=\"/rotations\"") && watch_now_html.contains("Customize"),
        "{watch_now_html}"
    );

    let detail = app
        .oneshot(
            Request::builder()
                .uri("/rotations/custom/20")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(detail.status(), StatusCode::OK);
    let detail_html = text(detail).await;
    assert!(
        detail_html.contains("Edit lineup")
            && detail_html.contains("/rotations/custom/20/edit?surface=detail"),
        "{detail_html}"
    );
}

#[tokio::test]
async fn manage_lineups_web_create_edit_enable_reorder_delete_and_watch_now_reconcile() {
    let fixture = Fixture::v1();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = Watchlists(database.clone());
    seed_seven_watchlists(&lists).await;
    let app = janus_v2::database_router(database);

    let manage = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/rotations")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(manage.status(), StatusCode::OK);
    let manage_html = text(manage).await;
    assert!(manage_html.contains("Manage Lineups"));
    assert!(manage_html.contains("Create lineup"));
    assert!(manage_html.contains("Custom · 9 lists · 7 available now"));
    assert!(manage_html.contains("Automatic"));
    assert!(
        manage_html.contains("Show <span class=\"visually-hidden\">Movies on Watch Now</span>")
    );

    let new_form = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/rotations/new")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(new_form.status(), StatusCode::OK);
    let new_form_html = text(new_form).await;
    assert!(new_form_html.contains("Paused List"));
    assert!(new_form_html.contains("Empty List"));

    let bad_create = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/rotations")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("hx-request", "true")
                .body(Body::from(
                    "name=movies&watchlistIds=1&watchlistIds=8&search=Movie",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_create.status(), StatusCode::OK);
    let bad_create_html = text(bad_create).await;
    assert!(bad_create_html.contains("Movies is reserved for an automatic lineup."));
    assert!(bad_create_html.contains("aria-invalid=\"true\""));
    assert!(bad_create_html.contains("value=\"Movie\""));

    let created = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/rotations")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("hx-request", "true")
                .body(Body::from(
                    "name=Late+Night&watchlistIds=1&watchlistIds=8&watchlistIds=9",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::NO_CONTENT);
    let trigger: serde_json::Value =
        serde_json::from_str(created.headers()["hx-trigger"].to_str().unwrap()).unwrap();
    let created_id = trigger["lineup-saved"]["id"].as_i64().unwrap();
    assert_eq!(trigger["lineup-saved"]["action"], "create");

    let system_edit = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/rotations/custom/1/edit")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(system_edit.status(), StatusCode::NOT_FOUND);

    let edited = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/rotations/custom/{created_id}"))
                .header("content-type", "application/x-www-form-urlencoded")
                .header("hx-request", "true")
                .body(Body::from(
                    "name=Midnight+Queue&watchlistIds=2&watchlistIds=8&surface=detail",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(edited.status(), StatusCode::NO_CONTENT);

    let detail_refresh = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/rotations/custom/{created_id}"))
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(detail_refresh.status(), StatusCode::OK);
    let detail_refresh_html = text(detail_refresh).await;
    assert!(detail_refresh_html.contains("Midnight Queue"));
    assert!(detail_refresh_html.contains("Feature 2"));
    assert!(!detail_refresh_html.contains("Paused Feature"));

    let toggled = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/rotations/enable")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("hx-request", "true")
                .body(Body::from("reference=system:movie&enabled=false"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(toggled.status(), StatusCode::OK);
    let watch_now_after_disable = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let watch_now_html = text(watch_now_after_disable).await;
    assert!(!watch_now_html.contains("<h2 class=\"lineup-heading\">Movies</h2>"));
    assert!(watch_now_html.contains("Midnight Queue"));

    let bad_reorder = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/rotations/reorder")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("hx-request", "true")
                .body(Body::from(format!("references=custom:{created_id}")))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_reorder.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        bad_reorder.headers()["x-janus-message"],
        "Provide every lineup exactly once."
    );
    let bad_reorder_html = text(bad_reorder).await;
    assert!(bad_reorder_html.contains("id=\"lineup-reorder-error\""));
    assert!(bad_reorder_html.contains("Provide every lineup exactly once."));

    let reordered = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/rotations/reorder")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("hx-request", "true")
                .body(Body::from(format!(
                    "references=custom:{created_id},custom:20,system:movie,system:television,system:game,system:book,system:comic,custom:21"
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reordered.status(), StatusCode::OK);
    let reordered_html = text(reordered).await;
    assert!(
        reordered_html.find("Midnight Queue").unwrap()
            < reordered_html.find("Weekend Binge").unwrap()
    );

    let watch_now_reordered = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let watch_now_reordered_html = text(watch_now_reordered).await;
    assert!(
        watch_now_reordered_html.find("Midnight Queue").unwrap()
            < watch_now_reordered_html.find("Weekend Binge").unwrap()
    );

    let delete_form = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/rotations/custom/{created_id}/delete"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(delete_form.status(), StatusCode::OK);
    assert!(text(delete_form).await.contains("Delete Midnight Queue?"));

    let deleted = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/rotations/custom/{created_id}/delete"))
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(deleted.status(), StatusCode::NO_CONTENT);
    assert!(
        deleted.headers()["hx-trigger"]
            .to_str()
            .unwrap()
            .contains("lineup-deleted")
    );

    let gone = app
        .oneshot(
            Request::builder()
                .uri(format!("/rotations/custom/{created_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(gone.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn editor_watchlists_filters_and_clears_via_htmx() {
    let fixture = Fixture::v1();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);

    let filtered = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/rotations/editor-watchlists?search=caf%C3%A9&watchlistIds=41")
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(filtered.status(), StatusCode::OK);
    let filtered_html = text(filtered).await;
    assert!(filtered_html.contains("1 selected"), "{filtered_html}");
    assert!(filtered_html.contains("hx-swap-oob=\"outerHTML\""));
    assert!(filtered_html.contains("value=\"41\""));
    assert!(filtered_html.contains("checked"));

    let cleared = app
        .oneshot(
            Request::builder()
                .uri("/rotations/editor-watchlists?clear=true&watchlistIds=41")
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cleared.status(), StatusCode::OK);
    let cleared_html = text(cleared).await;
    assert!(cleared_html.contains("1 selected"), "{cleared_html}");
    assert!(cleared_html.contains("id=\"lineup-watchlist-search\""));
    assert!(cleared_html.contains("id=\"lineup-selected-only\""));
}

#[tokio::test]
async fn arrow_moves_use_current_order_and_keep_boundaries_stable() {
    let fixture = Fixture::v1();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = Watchlists(database.clone());
    let original = janus_v2::read_lineups(&lists).await.unwrap();
    let reference = original[0].reference();
    let app = janus_v2::database_router(database);
    for direction in ["up", "down", "down"] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/rotations/move")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("hx-request", "true")
                    .body(Body::from(format!(
                        "reference={reference}&direction={direction}"
                    )))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let html = text(response).await;
        assert!(!html.contains(r#""references":"#));
        assert!(html.contains("lineup-reorder-status"));
    }
    let reordered = janus_v2::read_lineups(&lists).await.unwrap();
    let mut expected = original
        .iter()
        .map(|lineup| lineup.reference())
        .collect::<Vec<_>>();
    expected.swap(0, 1);
    expected.swap(1, 2);
    assert_eq!(
        reordered
            .iter()
            .map(|lineup| lineup.reference())
            .collect::<Vec<_>>(),
        expected
    );

    for payload in [
        "reference=invalid&direction=up",
        "reference=system:movie&direction=sideways",
        "reference=custom:999999&direction=down",
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/rotations/move")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from(payload))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(response.status().is_client_error());
    }
    assert_eq!(janus_v2::read_lineups(&lists).await.unwrap(), reordered);
}

async fn watch_now_page(app: &axum::Router, uri: &str) -> String {
    let response = app
        .clone()
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    text(response).await
}

async fn skip_on_watch_now(app: &axum::Router, watchlist_id: i64, item_id: i64) -> String {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/watchlists/{watchlist_id}/rotate"))
                .header("content-type", "application/x-www-form-urlencoded")
                .header("hx-request", "true")
                .header("hx-current-url", "http://localhost/?lineup=custom-20")
                .body(Body::from(format!(
                    "surface=watch-now&itemId={item_id}&action=skip"
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    text(response).await
}

#[tokio::test]
async fn watch_now_skip_removes_the_card_and_undo_restores_it() {
    let fixture = Fixture::v1();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = Watchlists(database.clone());
    seed_seven_watchlists(&lists).await;
    let app = janus_v2::database_router(database);
    assert!(
        watch_now_page(&app, "/?lineup=custom-20")
            .await
            .contains("Feature 1")
    );

    let rotated = skip_on_watch_now(&app, 1, 100).await;
    assert!(rotated.contains("id=\"watch-now\""), "{rotated}");
    assert!(rotated.contains(">Undo<"), "{rotated}");
    assert!(
        !rotated.contains("id=\"card-menu-1-watch-now-custom-20\""),
        "{rotated}"
    );
    assert!(!rotated.contains("Feature 1"), "{rotated}");
    let reloaded = watch_now_page(&app, "/?lineup=custom-20").await;
    assert!(!reloaded.contains("Feature 1"), "{reloaded}");

    let undone = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/1/undo")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("hx-request", "true")
                .header("hx-current-url", "http://localhost/?lineup=custom-20")
                .body(Body::from(undo_form(&rotated)))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(undone.status(), StatusCode::OK);
    assert!(text(undone).await.contains("Feature 1"));
    assert!(
        watch_now_page(&app, "/?lineup=custom-20")
            .await
            .contains("Feature 1")
    );
}

#[tokio::test]
async fn watch_now_shows_the_empty_state_when_every_list_is_cooling() {
    let fixture = Fixture::v1();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = Watchlists(database.clone());
    seed_seven_watchlists(&lists).await;
    execute(&lists, "DELETE FROM watchlists WHERE id != 1", vec![]).await;
    let app = janus_v2::database_router(database);
    assert!(
        !watch_now_page(&app, "/")
            .await
            .contains("lineup-empty-state")
    );

    let rotated = skip_on_watch_now(&app, 1, 100).await;

    assert!(rotated.contains("lineup-empty-state"), "{rotated}");
}

#[tokio::test]
async fn a_custom_lineup_whose_only_member_cools_leaves_watch_now() {
    let fixture = Fixture::v1();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = Watchlists(database.clone());
    seed_seven_watchlists(&lists).await;
    execute(
        &lists,
        "INSERT INTO lineups(id, kind, system_key, name, enabled, rank) \
         VALUES (22, 'custom', NULL, 'Solo Night', 1, 7)",
        vec![],
    )
    .await;
    execute(
        &lists,
        "INSERT INTO lineup_watchlists(lineup_id, watchlist_id) VALUES (22, 1)",
        vec![],
    )
    .await;
    let app = janus_v2::database_router(database);
    let solo_chip = "data-watch-now-pick=\"custom-22\"";
    assert!(watch_now_page(&app, "/").await.contains(solo_chip));
    let staged = watch_now_page(&app, "/?lineup=custom-22").await;
    assert!(
        staged.contains("data-watch-now-stage=\"custom-22\""),
        "{staged}"
    );
    assert!(staged.contains("data-watch-now-back"), "{staged}");
    assert!(!staged.contains(">View all<"), "{staged}");

    assert_eq!(
        lists.skip_watchlist(1).await.unwrap(),
        janus_v2::SkipOutcome::Skipped
    );

    let html = watch_now_page(&app, "/").await;
    assert!(!html.contains(solo_chip), "{html}");
    let html = watch_now_page(&app, "/?lineup=custom-22").await;
    assert!(!html.contains("data-watch-now-stage"), "{html}");
    assert!(html.contains("data-watch-now-pick"), "{html}");
    let detail = app
        .oneshot(
            Request::builder()
                .uri("/rotations/custom/22")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(detail.status(), StatusCode::OK);
    assert!(
        text(detail)
            .await
            .contains("No eligible watchlists in this lineup.")
    );
}

#[tokio::test]
async fn new_watchlist_appears_immediately_on_watch_now_cools_on_skip_and_returns_on_undo() {
    let fixture = Fixture::empty();
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let lists = Watchlists(database.clone());
    let app = janus_v2::database_router(database);

    let created = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists")
                .header("content-type", "application/json")
                .body(Body::from(
                    serde_json::json!({"name":"Fresh Picks","description":""}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);
    let created: serde_json::Value = serde_json::from_str(&text(created).await).unwrap();
    let watchlist_id = created["watchlist"]["id"].as_i64().unwrap();

    let added = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/search/add")
                .header("content-type", "application/json")
                .header("accept", "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "watchlistId": watchlist_id,
                        "provider": "custom",
                        "providerId": "custom-fresh-1",
                        "mediaType": "movie",
                        "title": "Arrival"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(added.status(), StatusCode::OK);
    let item_id = lists.detail(watchlist_id).await.unwrap().unwrap().items[0].id;

    let initial = watch_now_page(&app, "/").await;
    assert!(initial.contains("Fresh Picks"), "{initial}");
    assert!(initial.contains("Arrival"), "{initial}");
    assert!(!initial.contains("lineup-empty-state"), "{initial}");
    for path in ["/", "/?lineup=system-movie"] {
        let html = watch_now_page(&app, path).await;
        assert!(
            html.contains("data-watch-now-stage=\"system-movie\""),
            "{path}: {html}"
        );
        assert!(!html.contains("data-watch-now-back"), "{path}: {html}");
    }

    let rotated = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/watchlists/{watchlist_id}/rotate"))
                .header("content-type", "application/x-www-form-urlencoded")
                .header("hx-request", "true")
                .header("hx-current-url", "http://localhost/")
                .body(Body::from(format!(
                    "surface=watch-now&itemId={item_id}&action=skip"
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rotated.status(), StatusCode::OK);
    let rotated_html = text(rotated).await;
    assert!(
        rotated_html.contains("lineup-empty-state"),
        "{rotated_html}"
    );
    assert!(!rotated_html.contains("Arrival"), "{rotated_html}");
    assert!(rotated_html.contains(">Undo<"), "{rotated_html}");
    assert!(
        watch_now_page(&app, "/")
            .await
            .contains("lineup-empty-state")
    );

    let undone = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/watchlists/{watchlist_id}/undo"))
                .header("content-type", "application/x-www-form-urlencoded")
                .header("hx-request", "true")
                .header("hx-current-url", "http://localhost/")
                .body(Body::from(undo_form(&rotated_html)))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(undone.status(), StatusCode::OK);
    let undone_html = text(undone).await;
    assert!(undone_html.contains("Fresh Picks"), "{undone_html}");
    assert!(undone_html.contains("Arrival"), "{undone_html}");
    let reloaded = watch_now_page(&app, "/").await;
    assert!(reloaded.contains("Fresh Picks"), "{reloaded}");
    assert!(reloaded.contains("Arrival"), "{reloaded}");
}
