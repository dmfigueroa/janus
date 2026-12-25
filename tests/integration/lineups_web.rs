use crate::common::{empty_memory_db, seeded_memory_db};
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use janus_v2::Watchlists;
use sea_orm::{ConnectionTrait, DbBackend, Statement, Value};
use tower::ServiceExt;

async fn execute(lists: &Watchlists, sql: &str, values: Vec<Value>) {
    lists.0.execute_raw(Statement::from_sql_and_values(DbBackend::Sqlite, sql, values)).await.unwrap();
}

async fn text(response: axum::response::Response) -> String {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn undo_form(html: &str) -> String {
    let start = html.find("notification-action-form").expect("undo form");
    let form = &html[start..];
    ["surface", "lineupId", "query", "cursor", "itemId", "action", "previousPosition", "appliedPosition"]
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
        execute(lists, "INSERT INTO watchlists(id, name, item_order_mode, created_at, last_watched_at) VALUES(?, ?, 'release', ?, ?)", vec![index.into(), format!("Movie List {index}").into(), timestamp.clone().into(), timestamp.into()]).await;
        let (media_type, parent_title, season, episode) = if index == 4 {
            ("episode", Some("Clone Wars"), Some(1_i64), Some("2"))
        } else {
            ("movie", None, None, None)
        };
        execute(lists, "INSERT INTO watchlist_items(id, watchlist_id, tmdb_id, source, media_type, title, parent_title, season, episode, is_watched, added_at) VALUES(?, ?, ?, 'tmdb', ?, ?, ?, ?, ?, 0, '2024-01-01 00:00:00')", vec![(index * 100).into(), index.into(), format!("ext-{index}").into(), media_type.into(), format!("Feature {index}").into(), parent_title.map(str::to_owned).into(), season.into(), episode.map(str::to_owned).into()]).await;
    }
    execute(lists, "INSERT INTO watchlists(id, name, item_order_mode, created_at, paused_at) VALUES (8, 'Paused List', 'release', '2024-01-01 00:00:00', '2024-02-01 00:00:00'), (9, 'Empty List', 'release', '2024-01-01 00:00:00', NULL)", vec![]).await;
    execute(lists, "INSERT INTO watchlist_items(id, watchlist_id, tmdb_id, source, media_type, title, is_watched, added_at) VALUES(800, 8, 'ext-8', 'tmdb', 'movie', 'Paused Feature', 0, '2024-01-01 00:00:00')", vec![]).await;
    execute(lists, "INSERT INTO lineups(id, kind, system_key, name, enabled, rank) VALUES (1, 'system', 'movie', 'Movies', 1, 1), (2, 'system', 'television', 'TV', 1, 2), (3, 'system', 'game', 'Games', 1, 3), (4, 'system', 'book', 'Books', 1, 4), (5, 'system', 'comic', 'Comics', 1, 5), (20, 'custom', NULL, 'Weekend Binge', 1, 0), (21, 'custom', NULL, 'Hidden Custom', 0, 6)", vec![]).await;
    for watchlist_id in 1..=9_i64 {
        execute(
            lists,
            "INSERT INTO lineup_watchlists(lineup_id, watchlist_id) VALUES(20, ?)",
            vec![watchlist_id.into()],
        )
        .await;
    }
    execute(lists, "INSERT INTO lineup_watchlists(lineup_id, watchlist_id) VALUES(21, 1)", vec![]).await;
}

async fn watch_now_page(app: &axum::Router, uri: &str) -> String {
    let response = app.clone().oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap()).await.unwrap();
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
                .body(Body::from(format!("surface=watch-now&itemId={item_id}&action=skip")))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    text(response).await
}

#[tokio::test]
async fn watch_now_renders_ordered_lineups_links_and_unique_menu_ids() {
    let database = seeded_memory_db().await;
    seed_seven_watchlists(&Watchlists(database.clone())).await;
    let app = janus_v2::database_router(database);
    let html = watch_now_page(&app, "/").await;
    assert!(
        html.find("data-watch-now-pick=\"custom-20\"").unwrap()
            < html.find("data-watch-now-pick=\"system-movie\"").unwrap()
    );
    assert!(
        html.find("data-watch-now-pick=\"system-movie\"").unwrap()
            < html.find("data-watch-now-pick=\"system-television\"").unwrap()
    );
    assert!(
        html.contains("href=\"/rotations\"")
            && html.contains("Customize")
            && !html.contains("Hidden Custom")
            && !html.contains("Paused Feature")
    );

    let stage = watch_now_page(&app, "/?lineup=custom-20").await;
    assert!(
        stage.contains("href=\"/rotations/custom/20\"")
            && stage.contains("Clone Wars • S1:E2")
            && stage.contains(">View all<")
    );
    assert!(
        stage.contains("id=\"card-menu-1-watch-now-custom-20\"")
            && !stage.contains("id=\"card-menu-1-watch-now-system-movie\"")
    );

    let detail = watch_now_page(&app, "/rotations/custom/20").await;
    assert!(detail.contains("Edit lineup") && detail.contains("/rotations/custom/20/edit?surface=detail"));
}

#[tokio::test]
async fn watch_now_honors_lineup_query_htmx_navigation_and_rotation() {
    let database = seeded_memory_db().await;
    seed_seven_watchlists(&Watchlists(database.clone())).await;
    let app = janus_v2::database_router(database);
    let selected = text(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/?lineup=system-movie")
                    .header("hx-request", "true")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(
        !selected.contains("<!doctype html>")
            && selected.contains("data-watch-now-stage=\"system-movie\"")
            && selected.contains("data-watch-now-back")
    );

    let back = text(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/")
                    .header("hx-request", "true")
                    .header("hx-current-url", "http://localhost:3001/?lineup=system-movie")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(back.contains("data-watch-now-pick"));

    let refresh = text(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/")
                    .header("hx-request", "true")
                    .header("hx-trigger", "watch-now-refresh")
                    .header("hx-current-url", "http://localhost:3001/?lineup=system-movie")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(refresh.contains("data-watch-now-stage=\"system-movie\""));

    let rotated = text(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/watchlists/1/rotate")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("hx-request", "true")
                    .header("hx-current-url", "http://localhost:3001/?lineup=system-movie")
                    .body(Body::from("surface=watch-now&itemId=100&action=skip"))
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(rotated.contains("data-watch-now-stage=\"system-movie\"") && rotated.contains("moved to back of rotation"));

    let watched = text(
        app.oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists/4/rotate")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("hx-request", "true")
                .header("hx-current-url", "http://localhost:3001/?lineup=system-television")
                .body(Body::from("surface=watch-now&itemId=400&action=watched"))
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(watched.contains("Marked S1:E2 • Feature 4 watched"));
}

#[tokio::test]
async fn custom_lineup_detail_renders_all_eligible_and_rejects_invalid_or_system_ids() {
    let database = seeded_memory_db().await;
    let lists = Watchlists(database.clone());
    seed_seven_watchlists(&lists).await;
    execute(&lists, "INSERT INTO lineups(id, kind, system_key, name, enabled, rank) VALUES (22, 'custom', NULL, 'Empty Custom', 1, 7)", vec![]).await;
    let app = janus_v2::database_router(database);
    let html = watch_now_page(&app, "/rotations/custom/20").await;
    assert!(
        html.contains("Weekend Binge")
            && html.contains("Feature 1")
            && html.contains("Feature 7")
            && !html.contains("Paused Feature")
    );
    assert!(watch_now_page(&app, "/rotations/custom/22").await.contains("No eligible watchlists in this lineup."));
    for bad_path in [
        "/rotations/custom/1",
        "/rotations/custom/0",
        "/rotations/custom/-5",
        "/rotations/custom/abc",
        "/rotations/custom/99999",
    ] {
        assert_eq!(
            app.clone().oneshot(Request::builder().uri(bad_path).body(Body::empty()).unwrap()).await.unwrap().status(),
            StatusCode::NOT_FOUND,
            "{bad_path}"
        );
    }
}

#[tokio::test]
async fn custom_lineup_card_rotation_and_undo_refresh_lineup_detail_and_redirect_non_htmx() {
    let database = seeded_memory_db().await;
    seed_seven_watchlists(&Watchlists(database.clone())).await;
    let app = janus_v2::database_router(database);
    let html = text(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/watchlists/1/rotate")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("hx-request", "true")
                    .body(Body::from("surface=lineup&lineupId=20&itemId=100&action=skip"))
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(html.contains("id=\"lineup-detail\"") && html.contains("Feature 2") && !html.contains("Feature 1"));
    let undone_html = text(
        app.clone()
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
            .unwrap(),
    )
    .await;
    assert!(undone_html.find("Feature 1").unwrap() < undone_html.find("Feature 2").unwrap());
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
    assert_eq!(
        (redirect.status(), redirect.headers()["location"].to_str().unwrap()),
        (StatusCode::SEE_OTHER, "/rotations/custom/20")
    );
}

#[tokio::test]
async fn manage_lineups_web_create_edit_enable_reorder_delete_and_watch_now_reconcile() {
    let database = seeded_memory_db().await;
    seed_seven_watchlists(&Watchlists(database.clone())).await;
    let app = janus_v2::database_router(database);
    let manage_html = watch_now_page(&app, "/rotations").await;
    assert!(manage_html.contains("Manage Lineups") && manage_html.contains("Custom · 9 lists · 7 available now"));

    let bad_create = text(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/rotations")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("hx-request", "true")
                    .body(Body::from("name=movies&watchlistIds=1&watchlistIds=8&search=Movie"))
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(
        bad_create.contains("Movies is reserved for an automatic lineup.")
            && bad_create.contains("aria-invalid=\"true\"")
    );

    let created = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/rotations")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("hx-request", "true")
                .body(Body::from("name=Late+Night&watchlistIds=1&watchlistIds=8&watchlistIds=9"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::NO_CONTENT);
    let trigger: serde_json::Value = serde_json::from_str(created.headers()["hx-trigger"].to_str().unwrap()).unwrap();
    let created_id = trigger["lineup-saved"]["id"].as_i64().unwrap();

    assert_eq!(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/rotations/custom/{created_id}"))
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("hx-request", "true")
                    .body(Body::from("name=Midnight+Queue&watchlistIds=2&watchlistIds=8&surface=detail"))
                    .unwrap()
            )
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    let detail_refresh = text(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/rotations/custom/{created_id}"))
                    .header("hx-request", "true")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(
        detail_refresh.contains("Midnight Queue")
            && detail_refresh.contains("Feature 2")
            && !detail_refresh.contains("Paused Feature")
    );

    assert_eq!(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/rotations/enable")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("hx-request", "true")
                    .body(Body::from("reference=system:movie&enabled=false"))
                    .unwrap()
            )
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let watch_now_html = watch_now_page(&app, "/").await;
    assert!(
        !watch_now_html.contains("<h2 class=\"lineup-heading\">Movies</h2>")
            && watch_now_html.contains("Midnight Queue")
    );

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

    let reordered = text(app.clone().oneshot(Request::builder().method("POST").uri("/rotations/reorder").header("content-type", "application/x-www-form-urlencoded").header("hx-request", "true").body(Body::from(format!("references=custom:{created_id},custom:20,system:movie,system:television,system:game,system:book,system:comic,custom:21"))).unwrap()).await.unwrap()).await;
    assert!(reordered.find("Midnight Queue").unwrap() < reordered.find("Weekend Binge").unwrap());

    assert_eq!(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/rotations/custom/{created_id}/delete"))
                    .header("hx-request", "true")
                    .body(Body::empty())
                    .unwrap()
            )
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.oneshot(Request::builder().uri(format!("/rotations/custom/{created_id}")).body(Body::empty()).unwrap())
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn editor_watchlists_filters_and_clears_via_htmx() {
    let app = janus_v2::database_router(seeded_memory_db().await);
    let filtered_html = text(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/rotations/editor-watchlists?search=caf%C3%A9&watchlistIds=41")
                    .header("hx-request", "true")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(
        filtered_html.contains("1 selected")
            && filtered_html.contains("hx-swap-oob=\"outerHTML\"")
            && filtered_html.contains("value=\"41\"")
    );
    let cleared_html = text(
        app.oneshot(
            Request::builder()
                .uri("/rotations/editor-watchlists?clear=true&watchlistIds=41")
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert!(cleared_html.contains("1 selected") && cleared_html.contains("id=\"lineup-watchlist-search\""));
}

#[tokio::test]
async fn arrow_moves_use_current_order_and_keep_boundaries_stable() {
    let database = seeded_memory_db().await;
    let lists = Watchlists(database.clone());
    let original = janus_v2::read_lineups(&lists).await.unwrap();
    let reference = original[0].reference();
    let app = janus_v2::database_router(database);
    for direction in ["up", "down", "down"] {
        let html = text(
            app.clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/rotations/move")
                        .header("content-type", "application/x-www-form-urlencoded")
                        .header("hx-request", "true")
                        .body(Body::from(format!("reference={reference}&direction={direction}")))
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert!(html.contains("lineup-reorder-status"));
    }
    let mut expected = original.iter().map(|lineup| lineup.reference()).collect::<Vec<_>>();
    expected.swap(0, 1);
    expected.swap(1, 2);
    assert_eq!(
        janus_v2::read_lineups(&lists).await.unwrap().iter().map(|lineup| lineup.reference()).collect::<Vec<_>>(),
        expected
    );
    for payload in [
        "reference=invalid&direction=up",
        "reference=system:movie&direction=sideways",
        "reference=custom:999999&direction=down",
    ] {
        assert!(
            app.clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/rotations/move")
                        .header("content-type", "application/x-www-form-urlencoded")
                        .body(Body::from(payload))
                        .unwrap()
                )
                .await
                .unwrap()
                .status()
                .is_client_error()
        );
    }
}

#[tokio::test]
async fn watch_now_skip_removes_the_card_and_undo_restores_it() {
    let database = seeded_memory_db().await;
    seed_seven_watchlists(&Watchlists(database.clone())).await;
    let app = janus_v2::database_router(database);
    let rotated = skip_on_watch_now(&app, 1, 100).await;
    assert!(!rotated.contains("Feature 1") && rotated.contains(">Undo<"));
    assert!(!watch_now_page(&app, "/?lineup=custom-20").await.contains("Feature 1"));
    let undone = text(
        app.clone()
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
            .unwrap(),
    )
    .await;
    assert!(undone.contains("Feature 1") && watch_now_page(&app, "/?lineup=custom-20").await.contains("Feature 1"));
}

#[tokio::test]
async fn cooling_last_member_leaves_custom_lineup_and_shows_empty_state() {
    let database = seeded_memory_db().await;
    let lists = Watchlists(database.clone());
    seed_seven_watchlists(&lists).await;
    execute(&lists, "INSERT INTO lineups(id, kind, system_key, name, enabled, rank) VALUES (22, 'custom', NULL, 'Solo Night', 1, 7)", vec![]).await;
    execute(&lists, "INSERT INTO lineup_watchlists(lineup_id, watchlist_id) VALUES (22, 1)", vec![]).await;
    let app = janus_v2::database_router(database.clone());
    assert!(watch_now_page(&app, "/").await.contains("data-watch-now-pick=\"custom-22\""));
    assert_eq!(lists.skip_watchlist(1).await.unwrap(), janus_v2::SkipOutcome::Skipped);
    assert!(!watch_now_page(&app, "/").await.contains("data-watch-now-pick=\"custom-22\""));
    assert!(watch_now_page(&app, "/rotations/custom/22").await.contains("No eligible watchlists in this lineup."));

    let solo_db = seeded_memory_db().await;
    let solo_lists = Watchlists(solo_db.clone());
    seed_seven_watchlists(&solo_lists).await;
    execute(&solo_lists, "DELETE FROM watchlists WHERE id != 1", vec![]).await;
    let solo_app = janus_v2::database_router(solo_db);
    assert!(skip_on_watch_now(&solo_app, 1, 100).await.contains("lineup-empty-state"));
}

#[tokio::test]
async fn new_watchlist_appears_immediately_on_watch_now_cools_on_skip_and_returns_on_undo() {
    let database = empty_memory_db().await;
    let lists = Watchlists(database.clone());
    let app = janus_v2::database_router(database);

    let created = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/watchlists")
                .header("content-type", "application/json")
                .body(Body::from(serde_json::json!({"name":"Fresh Picks","description":""}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);
    let created: serde_json::Value = serde_json::from_str(&text(created).await).unwrap();
    let watchlist_id = created["watchlist"]["id"].as_i64().unwrap();

    let added = app.clone().oneshot(Request::builder().method("POST").uri("/search/add").header("content-type", "application/json").header("accept", "application/json").body(Body::from(serde_json::json!({"watchlistId": watchlist_id, "provider": "custom", "providerId": "custom-fresh-1", "mediaType": "movie", "title": "Arrival"}).to_string())).unwrap()).await.unwrap();
    assert_eq!(added.status(), StatusCode::OK);
    let item_id = lists.detail(watchlist_id).await.unwrap().unwrap().items[0].id;

    let initial = watch_now_page(&app, "/").await;
    assert!(initial.contains("Fresh Picks") && initial.contains("Arrival") && !initial.contains("lineup-empty-state"));
    let rotated = text(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/watchlists/{watchlist_id}/rotate"))
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("hx-request", "true")
                    .header("hx-current-url", "http://localhost/")
                    .body(Body::from(format!("surface=watch-now&itemId={item_id}&action=skip")))
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(rotated.contains("lineup-empty-state") && !rotated.contains("Arrival") && rotated.contains(">Undo<"));
    assert!(watch_now_page(&app, "/").await.contains("lineup-empty-state"));

    let undone = text(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/watchlists/{watchlist_id}/undo"))
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("hx-request", "true")
                    .header("hx-current-url", "http://localhost/")
                    .body(Body::from(undo_form(&rotated)))
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(undone.contains("Fresh Picks") && undone.contains("Arrival"));
    assert!(watch_now_page(&app, "/").await.contains("Arrival"));
}
