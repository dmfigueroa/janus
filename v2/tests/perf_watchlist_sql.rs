mod common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{Fixture, body, change_v1};
use sea_orm::DatabaseConnection;
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tower::ServiceExt;

const RUNS: usize = 7;
const WARMUP: usize = 2;

struct StatementCounter(Arc<AtomicUsize>);

impl StatementCounter {
    fn new() -> Self {
        Self(Arc::new(AtomicUsize::new(0)))
    }

    fn install(&self, database: &mut DatabaseConnection) {
        let statements = Arc::clone(&self.0);
        database.set_metric_callback(move |_| {
            statements.fetch_add(1, Ordering::Relaxed);
        });
    }

    fn take(&self) -> usize {
        self.0.swap(0, Ordering::Relaxed)
    }
}

fn median(samples: &mut [Duration]) -> Duration {
    samples.sort_unstable();
    samples[samples.len() / 2]
}

fn range(samples: &[Duration]) -> (Duration, Duration) {
    (
        *samples.iter().min().expect("samples"),
        *samples.iter().max().expect("samples"),
    )
}

fn json_reorder_body(moved: i64, reference: i64, position: &str) -> Body {
    Body::from(
        json!({"movedItemId":moved,"referenceItemId":reference,"position":position}).to_string(),
    )
}

fn last_before_first_ids(items: &[janus_v2::WatchlistItem]) -> (i64, i64) {
    (items[items.len() - 1].id, items[0].id)
}

async fn timed_summaries(lists: &janus_v2::Watchlists) -> (Duration, usize) {
    let started = Instant::now();
    let summaries = lists.all_summaries().await.unwrap();
    (started.elapsed(), summaries.len())
}

async fn timed_reorder(
    app: axum::Router,
    watchlist_id: i64,
    moved: i64,
    reference: i64,
) -> (Duration, StatusCode, bool) {
    let started = Instant::now();
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/v2/watchlists/{watchlist_id}/reorder"))
                .header("content-type", "application/json")
                .body(json_reorder_body(moved, reference, "before"))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let payload: Value = serde_json::from_str(&body(response).await).unwrap();
    (
        started.elapsed(),
        status,
        payload.get("success").and_then(Value::as_bool) == Some(true),
    )
}

#[tokio::test]
#[ignore = "manual microbench; run tools/bench-v2-watchlist-sql.sh"]
async fn bench_summary_and_reorder() {
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "perf-scale");

    let mut summary_database = janus_v2::open_database(&fixture.0).await.unwrap();
    let summary_counter = StatementCounter::new();
    summary_counter.install(&mut summary_database);
    let summary_lists = janus_v2::Watchlists(summary_database);

    for _ in 0..WARMUP {
        let _ = timed_summaries(&summary_lists).await;
    }
    summary_counter.take();

    let mut summary_times = Vec::with_capacity(RUNS);
    let mut summary_statements = Vec::with_capacity(RUNS);
    let mut summary_count = 0;
    for _ in 0..RUNS {
        let (elapsed, count) = timed_summaries(&summary_lists).await;
        summary_count = count;
        summary_times.push(elapsed);
        summary_statements.push(summary_counter.take());
    }

    let custom = summary_lists
        .all_summaries()
        .await
        .unwrap()
        .into_iter()
        .find(|summary| summary.watchlist.name == "Perf custom 500")
        .expect("perf custom watchlist");
    let custom_id = custom.watchlist.id;
    let detail = summary_lists.detail(custom_id).await.unwrap().unwrap();
    assert_eq!(detail.items.len(), 500);

    let mut reorder_database = janus_v2::open_database(&fixture.0).await.unwrap();
    let reorder_counter = StatementCounter::new();
    reorder_counter.install(&mut reorder_database);
    let reorder_lists = janus_v2::Watchlists(reorder_database.clone());
    let reorder_app = janus_v2::database_router(reorder_database);

    for _ in 0..WARMUP {
        let items = reorder_lists
            .detail(custom_id)
            .await
            .unwrap()
            .unwrap()
            .items;
        let (moved_item_id, reference_item_id) = last_before_first_ids(&items);
        let (elapsed, status, success) = timed_reorder(
            reorder_app.clone(),
            custom_id,
            moved_item_id,
            reference_item_id,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "warmup reorder status");
        assert!(success, "warmup reorder success in {elapsed:?}");
    }
    reorder_counter.take();

    let mut reorder_times = Vec::with_capacity(RUNS);
    let mut reorder_statements = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let items = reorder_lists
            .detail(custom_id)
            .await
            .unwrap()
            .unwrap()
            .items;
        let (moved_item_id, reference_item_id) = last_before_first_ids(&items);
        let (elapsed, status, success) = timed_reorder(
            reorder_app.clone(),
            custom_id,
            moved_item_id,
            reference_item_id,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(success, "reorder failed");
        reorder_times.push(elapsed);
        reorder_statements.push(reorder_counter.take());
    }

    let summary_median = median(&mut summary_times.clone());
    let (summary_min, summary_max) = range(&summary_times);
    let reorder_median = median(&mut reorder_times.clone());
    let (reorder_min, reorder_max) = range(&reorder_times);

    println!(
        "PERF_LABEL={}",
        std::env::var("PERF_LABEL").unwrap_or_else(|_| "baseline".into())
    );
    println!("SUMMARY_WATCHLISTS={summary_count}");
    println!(
        "SUMMARY_MEDIAN_MS={:.3}",
        summary_median.as_secs_f64() * 1000.0
    );
    println!(
        "SUMMARY_RANGE_MS={:.3},{:.3}",
        summary_min.as_secs_f64() * 1000.0,
        summary_max.as_secs_f64() * 1000.0
    );
    println!("SUMMARY_STATEMENTS_MEDIAN={}", {
        let mut values = summary_statements.clone();
        values.sort_unstable();
        values[values.len() / 2]
    });
    println!(
        "REORDER_MEDIAN_MS={:.3}",
        reorder_median.as_secs_f64() * 1000.0
    );
    println!(
        "REORDER_RANGE_MS={:.3},{:.3}",
        reorder_min.as_secs_f64() * 1000.0,
        reorder_max.as_secs_f64() * 1000.0
    );
    println!("REORDER_STATEMENTS_MEDIAN={}", {
        let mut values = reorder_statements.clone();
        values.sort_unstable();
        values[values.len() / 2]
    });
    println!("REORDER_STATEMENTS_SAMPLES={reorder_statements:?}");
    println!("SUMMARY_STATEMENTS_SAMPLES={summary_statements:?}");
    println!("RUNS={RUNS}");
}
