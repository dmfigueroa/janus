use crate::harness::{open_client, set_viewport, wait_until};
use janus_v2::{LineupReference, Watchlists, create_custom_lineup, set_lineup_watchlists};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement, Value as DbValue};
use std::{sync::mpsc, thread, time::Duration};

async fn spawn_isolated_lineup_server() -> (String, i64) {
    let (ready_tx, ready_rx) = mpsc::channel();
    thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("isolated live-sync runtime");
        runtime.block_on(async move {
            let database = janus_v2::open_in_memory_database().await.expect("open in-memory live-sync db");
            let lineup_id = seed_lineup_fixture(&database).await;
            let app = janus_v2::database_router(database);
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind live-sync port");
            let address = listener.local_addr().expect("live-sync local addr");
            let _ = ready_tx.send((format!("http://127.0.0.1:{}", address.port()), lineup_id));
            let _ = axum::serve(listener, app).await;
        });
    });
    ready_rx.recv().expect("isolated live-sync server ready")
}

async fn seed_lineup_fixture(database: &DatabaseConnection) -> i64 {
    let watchlists = [
        (1_i64, "Alpha Movies", "movie", "Alpha One", "Alpha Two"),
        (2_i64, "Beta Books", "book", "Beta One", "Beta Two"),
        (3_i64, "Gamma Games", "game", "Gamma One", "Gamma Two"),
        (4_i64, "Delta Comics", "comic", "Delta One", "Delta Two"),
    ];
    for (index, (id, name, media_type, first_title, second_title)) in watchlists.into_iter().enumerate() {
        let stamp = format!("2024-01-01 00:0{index}:00.000");
        execute(
            database,
            "INSERT INTO watchlists(id, name, description, item_order_mode, last_watched_at) \
             VALUES(?, ?, 'Live sync fixture', 'release', ?)",
            vec![id.into(), name.into(), stamp.into()],
        )
        .await;
        for (offset, (title, date)) in
            [(first_title, "2020-01-01"), (second_title, "2021-01-01")].into_iter().enumerate()
        {
            let item_id = id * 10 + offset as i64;
            execute(
                database,
                "INSERT INTO watchlist_items(\
                    id, watchlist_id, tmdb_id, source, media_type, title, is_watched, release_date\
                 ) VALUES(?, ?, ?, 'custom', ?, ?, 0, ?)",
                vec![
                    item_id.into(),
                    id.into(),
                    format!("live-{item_id}").into(),
                    media_type.into(),
                    title.into(),
                    date.into(),
                ],
            )
            .await;
        }
    }
    let lists = Watchlists(database.clone());
    let lineup_id = create_custom_lineup(&lists, "Live Queue").await.expect("create Live Queue lineup");
    set_lineup_watchlists(&lists, LineupReference::Custom(lineup_id), &[1, 2, 3, 4])
        .await
        .expect("assign watchlists to Live Queue");
    lineup_id
}

async fn execute(database: &DatabaseConnection, sql: &str, values: Vec<DbValue>) {
    database
        .execute_raw(Statement::from_sql_and_values(DbBackend::Sqlite, sql, values))
        .await
        .expect("live-sync fixture SQL");
}

async fn picker_sub_text(client: &fantoccini::Client, key: &str) -> Option<String> {
    let script = format!(
        "return document.querySelector('[data-watch-now-pick=\"{key}\"] .watch-now-picker-sub')?.textContent?.trim() ?? null;"
    );
    client.execute(&script, vec![]).await.ok().and_then(|value| value.as_str().map(str::to_owned))
}

#[tokio::test]
#[ignore = "Large WebDriver smoke test: run with cargo test --locked --test browser -- --ignored --test-threads=1"]
async fn lineups_index_updates_after_watching_in_lineup_detail_and_navigating_back() {
    let (base, lineup_id) = spawn_isolated_lineup_server().await;
    let key = format!("custom-{lineup_id}");
    let client = open_client().await;
    set_viewport(&client, 1280, 900).await;

    client.goto(&format!("{base}/")).await.unwrap();
    wait_until(Duration::from_secs(10), "Live Queue shows 4 ready", || {
        let client = client.clone();
        let key = key.clone();
        async move { picker_sub_text(&client, &key).await.as_deref() == Some("4 ready · Custom") }
    })
    .await;

    // Enter lineup detail via HTMX push-url, mark the first item watched, and immediately press Browser Back.
    client
        .execute(&format!("document.querySelector('[data-watch-now-pick=\"{key}\"]').click();"), vec![])
        .await
        .unwrap();
    wait_until(Duration::from_secs(10), "lineup stage rendered", || {
        let client = client.clone();
        async move {
            client
                .execute("return document.querySelector('.watch-now-choice .watch-now-btn-primary') !== null;", vec![])
                .await
                .ok()
                .and_then(|value| value.as_bool())
                .unwrap_or(false)
        }
    })
    .await;

    client
        .execute("document.querySelector('.watch-now-choice .watch-now-btn-primary').click();", vec![])
        .await
        .unwrap();
    wait_until(Duration::from_secs(10), "stage advanced after watching Alpha One", || {
        let client = client.clone();
        async move {
            client
                .execute(
                    "const root = document.getElementById('watch-now'); return Boolean(root && !root.textContent.includes('Alpha One') && root.querySelector('.watch-now-choice') !== null);",
                    vec![],
                )
                .await
                .ok()
                .and_then(|value| value.as_bool())
                .unwrap_or(false)
        }
    })
    .await;

    client.execute("window.history.back();", vec![]).await.unwrap();
    wait_until(Duration::from_secs(10), "lineups index updates to 3 ready on cached history back", || {
        let client = client.clone();
        let key = key.clone();
        async move { picker_sub_text(&client, &key).await.as_deref() == Some("3 ready · Custom") }
    })
    .await;

    // Also verify HTMX history cache-miss restore keeps live-sync intact and reflects the latest state.
    client
        .execute(&format!("document.querySelector('[data-watch-now-pick=\"{key}\"]').click();"), vec![])
        .await
        .unwrap();
    wait_until(Duration::from_secs(10), "lineup stage re-entered", || {
        let client = client.clone();
        async move {
            client
                .execute("return document.querySelector('.watch-now-choice .watch-now-btn-primary') !== null;", vec![])
                .await
                .ok()
                .and_then(|value| value.as_bool())
                .unwrap_or(false)
        }
    })
    .await;
    client
        .execute("document.querySelector('.watch-now-choice .watch-now-btn-primary').click();", vec![])
        .await
        .unwrap();
    wait_until(Duration::from_secs(10), "stage advanced after watching Beta One", || {
        let client = client.clone();
        async move {
            client
                .execute(
                    "const root = document.getElementById('watch-now'); return Boolean(root && !root.textContent.includes('Beta One') && root.querySelector('.watch-now-choice') !== null);",
                    vec![],
                )
                .await
                .ok()
                .and_then(|value| value.as_bool())
                .unwrap_or(false)
        }
    })
    .await;
    client.execute("sessionStorage.clear(); window.history.back();", vec![]).await.unwrap();
    wait_until(Duration::from_secs(10), "lineups index updates to 2 ready on history cache miss", || {
        let client = client.clone();
        let key = key.clone();
        async move {
            let count_ok = picker_sub_text(&client, &key).await.as_deref() == Some("2 ready · Custom");
            let hook_ok = client
                .execute("return document.getElementById('watch-now-refresh') !== null;", vec![])
                .await
                .ok()
                .and_then(|value| value.as_bool())
                .unwrap_or(false);
            count_ok && hook_ok
        }
    })
    .await;

    client.close().await.unwrap();
}

#[tokio::test]
#[ignore = "Large WebDriver smoke test: run with cargo test --locked --test browser -- --ignored --test-threads=1"]
async fn second_session_updates_in_real_time_when_first_session_marks_item_watched() {
    let (base, lineup_id) = spawn_isolated_lineup_server().await;
    let key = format!("custom-{lineup_id}");
    let viewer = open_client().await;
    let writer = open_client().await;
    set_viewport(&viewer, 1280, 900).await;
    set_viewport(&writer, 1280, 900).await;

    viewer.goto(&format!("{base}/")).await.unwrap();
    wait_until(Duration::from_secs(10), "viewer sees 4 ready", || {
        let viewer = viewer.clone();
        let key = key.clone();
        async move { picker_sub_text(&viewer, &key).await.as_deref() == Some("4 ready · Custom") }
    })
    .await;

    writer.goto(&format!("{base}/?lineup={key}")).await.unwrap();
    wait_until(Duration::from_secs(10), "writer lineup stage loaded", || {
        let writer = writer.clone();
        async move {
            writer
                .execute("return document.querySelector('.watch-now-choice .watch-now-btn-primary') !== null;", vec![])
                .await
                .ok()
                .and_then(|value| value.as_bool())
                .unwrap_or(false)
        }
    })
    .await;

    writer
        .execute("document.querySelector('.watch-now-choice .watch-now-btn-primary').click();", vec![])
        .await
        .unwrap();

    wait_until(Duration::from_secs(10), "viewer updates live to 3 ready via SSE", || {
        let viewer = viewer.clone();
        let key = key.clone();
        async move { picker_sub_text(&viewer, &key).await.as_deref() == Some("3 ready · Custom") }
    })
    .await;

    writer.close().await.unwrap();
    viewer.close().await.unwrap();
}
