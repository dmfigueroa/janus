use crate::{
    bench::{
        BenchScale,
        seed::{ensure_janus_binary, seed_database},
    },
    verify::{
        cdp::CdpPage,
        process::{reserve_free_port, spawn_detached, stop_recorded_pid, wait_for_ready},
        sqlite::database_counts,
        state::find_chromium,
    },
};
use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub struct RunOptions {
    pub database_path: Option<PathBuf>,
    pub scale: BenchScale,
    pub iterations: usize,
    pub output_path: Option<PathBuf>,
    pub no_build: bool,
    pub keep_database: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScenarioResult {
    name: String,
    kind: &'static str,
    iterations: usize,
    median_total_ms: f64,
    median_net_ms: f64,
    dom_nodes: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BenchmarkReport {
    database_path: String,
    watchlists: i64,
    items: i64,
    iterations: usize,
    total_ms: f64,
    total_net_ms: f64,
    scenarios: Vec<ScenarioResult>,
}

pub async fn run_browser_benchmark(repo_root: &Path, options: RunOptions) -> Result<()> {
    let chromium = find_chromium().context("locating Chromium/Chrome for real-browser benchmarks")?;
    let binary = ensure_janus_binary(repo_root, true, options.no_build)?;

    let (database_path, temporary_db) = match options.database_path {
        Some(path) => (path, false),
        None => {
            let unique = format!("janus-bench-{}-{}.sqlite", std::process::id(), chrono::Utc::now().timestamp());
            (std::env::temp_dir().join(unique), !options.keep_database)
        }
    };

    if !database_path.is_file() || database_counts(&database_path).await.map(|(_, items)| items).unwrap_or(0) == 0 {
        eprintln!("Seeding benchmark database ({:?}) at {} ...", options.scale, database_path.display());
        let summary = seed_database(repo_root, &database_path, options.scale, true).await?;
        eprintln!(
            "Seeded {} watchlists, {} items, {} events ({:.1} MB) in {:.1}s",
            summary.watchlists,
            summary.items,
            summary.consumption_events,
            summary.file_bytes as f64 / (1024.0 * 1024.0),
            summary.elapsed_seconds
        );
    }

    let (watchlists, items) = database_counts(&database_path).await?;
    let port = reserve_free_port()?;
    let bind = format!("127.0.0.1:{port}");
    let base_url = format!("http://{bind}");
    let log_path = std::env::temp_dir().join(format!("janus-bench-server-{}.log", std::process::id()));
    let db_str = database_path.to_string_lossy().into_owned();

    let pid =
        spawn_detached(&binary, &[], repo_root, &[("DATABASE_URL", &db_str), ("JANUS_V2_BIND", &bind)], &log_path)?;
    let result =
        drive_benchmark(&chromium, &base_url, &database_path, watchlists, items, options.iterations, &log_path, pid)
            .await;
    let _ = stop_recorded_pid(Some(pid)).await;
    let _ = fs::remove_file(&log_path);
    if temporary_db {
        for suffix in ["", "-wal", "-shm"] {
            let _ = fs::remove_file(format!("{db_str}{suffix}"));
        }
    }

    let report = result?;
    print_table(&report);
    if let Some(output_path) = options.output_path {
        fs::write(&output_path, serde_json::to_string_pretty(&report)?)
            .with_context(|| format!("writing benchmark report to {}", output_path.display()))?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn drive_benchmark(
    chromium: &Path,
    base_url: &str,
    database_path: &Path,
    watchlists: i64,
    items: i64,
    iterations: usize,
    log_path: &Path,
    pid: u32,
) -> Result<BenchmarkReport> {
    let http = reqwest::Client::new();
    let ready_url = format!("{base_url}/health/ready");
    wait_for_ready(
        "janus-v2 benchmark server",
        pid,
        log_path,
        || async { http.get(&ready_url).send().await.is_ok_and(|response| response.status().is_success()) },
        Duration::from_secs(30),
    )
    .await?;

    // Warm watchlist_stats dirty flags once so cold-vs-warm measurements stay reproducible.
    let _ = http.get(format!("{base_url}/watchlists")).send().await;

    let page = CdpPage::launch(chromium, 1280, 800).await?;
    page.send("Network.setCacheDisabled", json!({ "cacheDisabled": true })).await?;

    let mut scenarios = Vec::new();
    let nav_routes = [
        ("GET / (Watch Now)", "/"),
        ("GET /watchlists", "/watchlists"),
        ("GET /watchlists?query=Crimson", "/watchlists?query=Crimson"),
        ("GET /watchlists/1 (100k release)", "/watchlists/1"),
        ("GET /watchlists/1?query=Starlight", "/watchlists/1?query=Starlight"),
        ("GET /watchlists/1?unwatched=false", "/watchlists/1?unwatched=false"),
        ("GET /watchlists/2 (100k custom)", "/watchlists/2"),
        ("GET /watchlists/3 (80k mostly watched)", "/watchlists/3"),
        ("GET /watchlists/4 (40k TV episodes)", "/watchlists/4"),
        ("GET /rotations (Manage Lineups)", "/rotations"),
        ("GET /search", "/search"),
    ];

    for (name, path) in nav_routes {
        scenarios.push(measure_navigation(&page, name, &format!("{base_url}{path}"), iterations).await?);
    }

    // Wrapped: 1 cold measurement + `iterations` warm measurements.
    let wrapped_url = format!("{base_url}/wrapped/2026");
    scenarios.push(measure_navigation(&page, "GET /wrapped/2026 (cold)", &wrapped_url, 1).await?);
    scenarios.push(measure_navigation(&page, "GET /wrapped/2026 (warm)", &wrapped_url, iterations).await?);

    // Interactive HTMX scenarios across Watch Now, 100k-item watchlist, and browse view.
    scenarios.push(
        measure_htmx(
            &page,
            "HTMX / Open Lineup Stage",
            &format!("{base_url}/"),
            "document.querySelector('[data-watch-now-pick]')?.click();",
            "/?lineup=",
            iterations,
        )
        .await?,
    );
    scenarios.push(
        measure_htmx(
            &page,
            "HTMX /watchlists/1 Mark Watched",
            &format!("{base_url}/watchlists/1"),
            "document.querySelector('.queue-watch, .item-status')?.click();",
            "/watched",
            iterations,
        )
        .await?,
    );
    scenarios.push(
        measure_htmx(
            &page,
            "HTMX /watchlists/1 Open Item Menu",
            &format!("{base_url}/watchlists/1"),
            "document.querySelector('[data-item-actions-trigger]')?.click();",
            "/menu",
            iterations,
        )
        .await?,
    );
    scenarios.push(
        measure_htmx(
            &page,
            "HTMX /watchlists Expand Completed",
            &format!("{base_url}/watchlists"),
            "document.querySelector('#watchlist-section-completed > summary')?.click();",
            "/sections/completed",
            iterations,
        )
        .await?,
    );

    let total_ms = scenarios.iter().map(|entry| entry.median_total_ms).sum();
    let total_net_ms = scenarios.iter().map(|entry| entry.median_net_ms).sum();
    Ok(BenchmarkReport {
        database_path: database_path.to_string_lossy().into_owned(),
        watchlists,
        items,
        iterations,
        total_ms: round_tenth(total_ms),
        total_net_ms: round_tenth(total_net_ms),
        scenarios,
    })
}

async fn measure_navigation(page: &CdpPage, name: &str, url: &str, iterations: usize) -> Result<ScenarioResult> {
    let mut totals = Vec::with_capacity(iterations);
    let mut nets = Vec::with_capacity(iterations);
    let mut dom_nodes = 0_i64;
    for _ in 0..iterations {
        let _ = page.navigate_and_wait_idle(url).await?;
        let metrics = page
            .eval_value(
                "new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => { \
                 const nav = performance.getEntriesByType('navigation')[0]; \
                 const total = nav ? (nav.loadEventEnd > 0 ? nav.loadEventEnd - nav.startTime : nav.domComplete - nav.startTime) : 0; \
                 resolve({ total, ttfb: nav ? nav.responseStart - nav.requestStart : 0, domNodes: document.getElementsByTagName('*').length }); \
                 })))",
            )
            .await?;
        let total_ms = metrics.get("total").and_then(|value| value.as_f64()).unwrap_or(0.0);
        let ttfb = metrics.get("ttfb").and_then(|value| value.as_f64()).unwrap_or(0.0);
        dom_nodes = metrics.get("domNodes").and_then(|value| value.as_i64()).unwrap_or(0);
        totals.push(total_ms);
        nets.push(ttfb);
    }
    Ok(ScenarioResult {
        name: name.to_owned(),
        kind: "navigation",
        iterations,
        median_total_ms: round_tenth(median(&totals)),
        median_net_ms: round_tenth(median(&nets)),
        dom_nodes,
    })
}

async fn measure_htmx(
    page: &CdpPage,
    name: &str,
    setup_url: &str,
    trigger_js: &str,
    path_hint: &str,
    iterations: usize,
) -> Result<ScenarioResult> {
    let mut totals = Vec::with_capacity(iterations);
    let mut nets = Vec::with_capacity(iterations);
    let mut dom_nodes = 0_i64;
    for _ in 0..iterations {
        let _ = page.navigate_and_wait_idle(setup_url).await?;
        let script = format!(
            "new Promise((resolve, reject) => {{ \
              const timer = setTimeout(() => reject(new Error('HTMX action timed out')), 25000); \
              const t0 = performance.now(); let reqStart = 0; let reqEnd = 0; \
              const hint = {hint}; \
              const matches = (e) => {{ const p = e.detail?.pathInfo?.requestPath || e.detail?.requestConfig?.path || ''; return !hint || p.includes(hint); }}; \
              const onBefore = (e) => {{ if (matches(e)) reqStart = performance.now(); }}; \
              const onAfter = (e) => {{ if (matches(e)) reqEnd = performance.now(); }}; \
              const onSettle = (e) => {{ \
                if (!matches(e)) return; \
                cleanup(); \
                requestAnimationFrame(() => requestAnimationFrame(() => resolve({{ \
                  totalMs: performance.now() - t0, \
                  netMs: reqEnd && reqStart ? reqEnd - reqStart : 0, \
                  domNodes: document.getElementsByTagName('*').length \
                }}))); \
              }}; \
              const cleanup = () => {{ clearTimeout(timer); document.body.removeEventListener('htmx:beforeRequest', onBefore); document.body.removeEventListener('htmx:afterRequest', onAfter); document.body.removeEventListener('htmx:afterSettle', onSettle); }}; \
              document.body.addEventListener('htmx:beforeRequest', onBefore); \
              document.body.addEventListener('htmx:afterRequest', onAfter); \
              document.body.addEventListener('htmx:afterSettle', onSettle); \
              {trigger_js} \
            }})",
            hint = serde_json::to_string(path_hint)?,
        );
        let metrics = page.eval_value(&script).await?;
        totals.push(metrics.get("totalMs").and_then(|value| value.as_f64()).unwrap_or(0.0));
        nets.push(metrics.get("netMs").and_then(|value| value.as_f64()).unwrap_or(0.0));
        dom_nodes = metrics.get("domNodes").and_then(|value| value.as_i64()).unwrap_or(0);
    }
    Ok(ScenarioResult {
        name: name.to_owned(),
        kind: "htmx",
        iterations,
        median_total_ms: round_tenth(median(&totals)),
        median_net_ms: round_tenth(median(&nets)),
        dom_nodes,
    })
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(|left, right| left.total_cmp(right));
    let mid = sorted.len() / 2;
    if sorted.is_empty() {
        0.0
    } else if sorted.len().is_multiple_of(2) {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    } else {
        sorted[mid]
    }
}

fn round_tenth(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn print_table(report: &BenchmarkReport) {
    println!(
        "\nJanus Real-Browser Benchmark ({} watchlists, {} items, {} iter median)",
        report.watchlists, report.items, report.iterations
    );
    println!("{:<42} {:>10} {:>10} {:>10}", "Scenario", "Net/TTFB", "Total", "DOM Nodes");
    println!("{}", "-".repeat(76));
    for entry in &report.scenarios {
        println!(
            "{:<42} {:>8.1}ms {:>8.1}ms {:>10}",
            entry.name, entry.median_net_ms, entry.median_total_ms, entry.dom_nodes
        );
    }
    println!("{}", "-".repeat(76));
    println!("{:<42} {:>8.1}ms {:>8.1}ms", "TOTAL", report.total_net_ms, report.total_ms);
}
