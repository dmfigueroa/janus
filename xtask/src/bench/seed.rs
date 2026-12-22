use crate::{
    bench::BenchScale,
    verify::process::{reserve_free_port, spawn_detached, stop_recorded_pid, wait_for_ready},
};
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Duration as ChronoDuration, TimeZone, Utc};
use serde::Serialize;
use sqlx::{
    Acquire, Row,
    sqlite::{SqliteConnectOptions, SqliteConnection, SqlitePoolOptions},
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const ADJECTIVES: &[&str] = &[
    "Crimson",
    "Midnight",
    "Quantum",
    "Velvet",
    "Solar",
    "Obsidian",
    "Golden",
    "Silver",
    "Neon",
    "Emerald",
    "Shadow",
    "Electric",
    "Astral",
    "Hidden",
    "Eternal",
    "Shattered",
    "Forgotten",
    "Silent",
    "Iron",
    "Crystal",
    "Lunar",
    "Chronicle",
    "Imperial",
    "Rogue",
    "Parallel",
    "Northern",
    "Southern",
    "Pacific",
    "Atlantic",
    "Cyber",
    "Arcane",
    "Mythic",
];

const NOUNS: &[&str] = &[
    "Horizon",
    "Odyssey",
    "Archive",
    "Chronicles",
    "Saga",
    "Trilogy",
    "Anthology",
    "Collection",
    "Universe",
    "Voyage",
    "Legacy",
    "Requiem",
    "Frontier",
    "Mirage",
    "Labyrinth",
    "Citadel",
    "Empire",
    "Protocol",
    "Nebula",
    "Echoes",
    "Paradox",
    "Voyager",
    "Vanguard",
    "Catalyst",
    "Eclipse",
    "Specter",
    "Beacon",
    "Dominion",
    "Nexus",
    "Symphony",
    "Tapestry",
    "Vault",
];

const POSTERS: &[Option<&str>] = &[
    Some("/1pdfLvkbY9ohJlCjQH2CZjjYVvJ.jpg"),
    Some("/7IiTTgloJzvGI1TAYymCfbfl3vT.jpg"),
    Some("/39wmItIWsg5sZMyRUHLkWBcuVCM.jpg"),
    Some("/8Gxv8gSFCU0XGDykEGv7zR1n2ua.jpg"),
    Some("/q6y0Go1tsGEsmtFryDOJo3dEmqu.jpg"),
    Some("/3bhkrj58Vtu7enYsRolD1fZdja1.jpg"),
    Some("/gEU2QniE6E77NI6lCU6MxlNBvIx.jpg"),
    Some("/7WsyChQLEftFiDOVTGkv3hFpyyt.jpg"),
    Some("/or06FN3Dka5tukK1e9sl16pB3iy.jpg"),
    Some("/d5iIlFn5s0ImszYzBPb8JPIfbXD.jpg"),
    Some("/qJ2tW6WMUDux911r6m7haRef0WH.jpg"),
    Some("/rCzpDGLbOoPwLjy3OAm5NUPOTrC.jpg"),
    None,
];

const MEDIA_SPECS: &[(&str, &str)] =
    &[("movie", "tmdb"), ("episode", "tmdb"), ("game", "rawg"), ("book", "google_books"), ("comic", "comicvine")];

#[derive(Clone, Copy)]
pub struct SeedConfig {
    pub active_watchlists_end: i64,
    pub completed_watchlists_end: i64,
    pub paused_watchlists_end: i64,
    pub total_watchlists: i64,
    pub mega_release_items: i64,
    pub mega_custom_items: i64,
    pub mostly_watched_items: i64,
    pub mostly_watched_cutoff: i64,
    pub tv_shows: i64,
    pub episodes_per_show: i64,
    pub active_items_per_list: i64,
    pub active_watched_cutoff: i64,
    pub inactive_items_per_list: i64,
    pub custom_lineups: i64,
    pub enabled_custom_lineups: i64,
    pub first_lineup_members: i64,
    pub watched_events_limit: i64,
    pub watched_events_current_year: i64,
    pub lifecycle_events: i64,
    pub compensating_events: i64,
}

impl SeedConfig {
    pub const fn for_scale(scale: BenchScale) -> Self {
        match scale {
            BenchScale::Stress => Self {
                active_watchlists_end: 1900,
                completed_watchlists_end: 2200,
                paused_watchlists_end: 2400,
                total_watchlists: 2500,
                mega_release_items: 100_000,
                mega_custom_items: 100_000,
                mostly_watched_items: 80_000,
                mostly_watched_cutoff: 79_000,
                tv_shows: 100,
                episodes_per_show: 400,
                active_items_per_list: 320,
                active_watched_cutoff: 160,
                inactive_items_per_list: 160,
                custom_lineups: 60,
                enabled_custom_lineups: 50,
                first_lineup_members: 1000,
                watched_events_limit: 488_000,
                watched_events_current_year: 150_000,
                lifecycle_events: 10_000,
                compensating_events: 2_000,
            },
            BenchScale::Small => Self {
                active_watchlists_end: 12,
                completed_watchlists_end: 14,
                paused_watchlists_end: 16,
                total_watchlists: 18,
                mega_release_items: 120,
                mega_custom_items: 120,
                mostly_watched_items: 80,
                mostly_watched_cutoff: 70,
                tv_shows: 4,
                episodes_per_show: 20,
                active_items_per_list: 24,
                active_watched_cutoff: 12,
                inactive_items_per_list: 12,
                custom_lineups: 4,
                enabled_custom_lineups: 3,
                first_lineup_members: 12,
                watched_events_limit: 200,
                watched_events_current_year: 80,
                lifecycle_events: 20,
                compensating_events: 5,
            },
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeedSummary {
    pub database_path: String,
    pub scale: &'static str,
    pub watchlists: i64,
    pub items: i64,
    pub lineups: i64,
    pub consumption_events: i64,
    pub file_bytes: u64,
    pub elapsed_seconds: f64,
}

struct DeterministicRng(u64);

impl DeterministicRng {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0
    }

    fn range_i64(&mut self, low: i64, high_inclusive: i64) -> i64 {
        let span = (high_inclusive - low + 1).max(1) as u64;
        low + (self.next_u64() % span) as i64
    }
}

pub async fn seed_database(
    repo_root: &Path,
    database_path: &Path,
    scale: BenchScale,
    no_build: bool,
) -> Result<SeedSummary> {
    let started = Instant::now();
    if let Some(parent) = database_path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    ensure_migrated_schema(repo_root, database_path, no_build).await?;

    let options = SqliteConnectOptions::new()
        .filename(database_path)
        .create_if_missing(false)
        .busy_timeout(Duration::from_secs(30));
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .with_context(|| format!("opening SQLite database at {}", database_path.display()))?;

    let mut connection = pool.acquire().await.context("acquiring SQLite connection")?;
    for pragma in [
        "PRAGMA journal_mode = WAL",
        "PRAGMA synchronous = OFF",
        "PRAGMA temp_store = MEMORY",
        "PRAGMA cache_size = -128000",
        "PRAGMA foreign_keys = OFF",
    ] {
        sqlx::query(pragma).execute(&mut *connection).await.with_context(|| format!("running {pragma}"))?;
    }

    let config = SeedConfig::for_scale(scale);
    let summary = populate_in_transaction(&mut connection, config, database_path, scale, started).await?;

    sqlx::query("PRAGMA foreign_keys = ON").execute(&mut *connection).await?;
    sqlx::query("ANALYZE").execute(&mut *connection).await?;
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)").execute(&mut *connection).await?;
    drop(connection);
    pool.close().await;

    let file_bytes = fs::metadata(database_path).map(|meta| meta.len()).unwrap_or(0);
    Ok(SeedSummary {
        file_bytes,
        elapsed_seconds: (started.elapsed().as_secs_f64() * 100.0).round() / 100.0,
        ..summary
    })
}

pub async fn populate_in_transaction(
    connection: &mut SqliteConnection,
    config: SeedConfig,
    database_path: &Path,
    scale: BenchScale,
    started: Instant,
) -> Result<SeedSummary> {
    let mut transaction = connection.begin().await.context("starting seed transaction")?;
    for statement in [
        "DELETE FROM annual_wrapped_snapshots",
        "DELETE FROM consumption_events",
        "DELETE FROM lineup_watchlists",
        "DELETE FROM watchlist_revisions",
        "DELETE FROM watchlist_items",
        "DELETE FROM watchlists",
        "DELETE FROM lineups WHERE kind = 'custom'",
    ] {
        sqlx::query(statement).execute(&mut *transaction).await?;
    }

    seed_system_lineups(&mut transaction).await?;
    let anchor_now = Utc.with_ymd_and_hms(2026, 12, 22, 12, 0, 0).single().context("valid benchmark anchor date")?;
    let mut rng = DeterministicRng::new(42);
    seed_watchlists(&mut transaction, config, anchor_now, &mut rng).await?;
    let total_lineups = seed_custom_lineups(&mut transaction, config, &mut rng).await?;
    let total_items = seed_items(&mut transaction, config, anchor_now).await?;
    let total_events = seed_consumption_events(&mut transaction, config).await?;

    transaction.commit().await.context("committing benchmark seed transaction")?;

    Ok(SeedSummary {
        database_path: database_path.to_string_lossy().into_owned(),
        scale: match scale {
            BenchScale::Stress => "stress",
            BenchScale::Small => "small",
        },
        watchlists: config.total_watchlists,
        items: total_items,
        lineups: total_lineups,
        consumption_events: total_events,
        file_bytes: 0,
        elapsed_seconds: started.elapsed().as_secs_f64(),
    })
}

async fn seed_system_lineups(transaction: &mut SqliteConnection) -> Result<()> {
    for (key, name, rank) in [
        ("movie", "Movies", 0_i64),
        ("television", "Television", 1),
        ("game", "Games", 2),
        ("book", "Books", 3),
        ("comic", "Comics", 4),
    ] {
        sqlx::query(
            "INSERT OR IGNORE INTO lineups (kind, system_key, name, enabled, rank) VALUES ('system', ?, ?, 1, ?)",
        )
        .bind(key)
        .bind(name)
        .bind(rank)
        .execute(&mut *transaction)
        .await?;
    }
    Ok(())
}

async fn seed_watchlists(
    transaction: &mut SqliteConnection,
    config: SeedConfig,
    now: DateTime<Utc>,
    rng: &mut DeterministicRng,
) -> Result<()> {
    let sql = "INSERT INTO watchlists \
               (id, name, description, created_at, item_order_mode, updated_at, last_watched_at, last_item_added_at, paused_at, rotation_entry_position) \
               VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, NULL)";
    for watchlist_id in 1..=config.total_watchlists {
        let created =
            now - ChronoDuration::days(rng.range_i64(30, 1800)) - ChronoDuration::seconds(rng.range_i64(0, 86_399));
        let created_text = created.format("%Y-%m-%d %H:%M:%S").to_string();
        let (last_watched, paused_at) = if watchlist_id <= 4 {
            let timestamp = (now - ChronoDuration::days(30 + watchlist_id)).format("%Y-%m-%d %H:%M:%S.000").to_string();
            (Some(timestamp), None)
        } else if watchlist_id <= config.active_watchlists_end {
            let delta = if watchlist_id % 20 == 0 {
                ChronoDuration::hours(rng.range_i64(1, 20))
            } else {
                ChronoDuration::days(rng.range_i64(2, 500)) + ChronoDuration::seconds(rng.range_i64(0, 86_399))
            };
            (Some((now - delta).format("%Y-%m-%d %H:%M:%S.000").to_string()), None)
        } else if watchlist_id <= config.completed_watchlists_end {
            let timestamp =
                (now - ChronoDuration::days(rng.range_i64(5, 400))).format("%Y-%m-%d %H:%M:%S.000").to_string();
            (Some(timestamp), None)
        } else if watchlist_id <= config.paused_watchlists_end {
            let lw = (now - ChronoDuration::days(rng.range_i64(10, 400))).format("%Y-%m-%d %H:%M:%S.000").to_string();
            let paused = (now - ChronoDuration::days(rng.range_i64(1, 120))).format("%Y-%m-%d %H:%M:%S").to_string();
            (Some(lw), Some(paused))
        } else {
            (None, None)
        };
        let (name, description, mode) = match watchlist_id {
            1 => (
                "Mega Release Franchise".to_owned(),
                format!("Massive release-order stress watchlist with {} titles.", config.mega_release_items),
                "release",
            ),
            2 => (
                "Mega Custom Anthology".to_owned(),
                format!("Massive custom-order stress watchlist with {} ranked entries.", config.mega_custom_items),
                "custom",
            ),
            3 => (
                "Mostly Watched Archive".to_owned(),
                format!(
                    "Heavily watched release-order watchlist ({} watched of {}).",
                    config.mostly_watched_cutoff, config.mostly_watched_items
                ),
                "release",
            ),
            4 => (
                "Huge TV Universe".to_owned(),
                format!(
                    "{} TV episodes across {} series.",
                    config.tv_shows * config.episodes_per_show,
                    config.tv_shows
                ),
                "release",
            ),
            _ => {
                let adjective = ADJECTIVES[((watchlist_id as usize) * 7) % ADJECTIVES.len()];
                let noun = NOUNS[((watchlist_id as usize) * 13) % NOUNS.len()];
                let accent = if watchlist_id % 37 == 0 { " Café" } else { "" };
                let mode = if watchlist_id % 3 == 0 { "custom" } else { "release" };
                (
                    format!("{adjective} {noun}{accent} #{watchlist_id}"),
                    format!(
                        "Curated stress watchlist #{watchlist_id} featuring {} {} picks.",
                        adjective.to_lowercase(),
                        noun.to_lowercase()
                    ),
                    mode,
                )
            }
        };
        let last_added =
            (now - ChronoDuration::days(rng.range_i64(0, 365))).format("%Y-%m-%d %H:%M:%S.000").to_string();
        sqlx::query(sql)
            .bind(watchlist_id)
            .bind(name)
            .bind(description)
            .bind(&created_text)
            .bind(mode)
            .bind(&created_text)
            .bind(last_watched)
            .bind(last_added)
            .bind(paused_at)
            .execute(&mut *transaction)
            .await?;
    }
    Ok(())
}

async fn seed_custom_lineups(
    transaction: &mut SqliteConnection,
    config: SeedConfig,
    rng: &mut DeterministicRng,
) -> Result<i64> {
    for index in 1..=config.custom_lineups {
        let enabled = i64::from(index <= config.enabled_custom_lineups);
        sqlx::query("INSERT INTO lineups (kind, system_key, name, enabled, rank) VALUES ('custom', NULL, ?, ?, ?)")
            .bind(format!("Custom Lineup {index:02}"))
            .bind(enabled)
            .bind(4 + index)
            .execute(&mut *transaction)
            .await?;
    }
    let custom_ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM lineups WHERE kind = 'custom' ORDER BY id")
        .fetch_all(&mut *transaction)
        .await?;
    let max_member = config.paused_watchlists_end.max(1);
    for (position, lineup_id) in custom_ids.iter().copied().enumerate() {
        if position == 0 {
            let limit = config.first_lineup_members.min(max_member);
            for watchlist_id in 1..=limit {
                sqlx::query("INSERT OR IGNORE INTO lineup_watchlists (lineup_id, watchlist_id) VALUES (?, ?)")
                    .bind(lineup_id)
                    .bind(watchlist_id)
                    .execute(&mut *transaction)
                    .await?;
            }
        } else {
            let member_count = rng.range_i64(40.min(max_member), 250.min(max_member));
            for _ in 0..member_count {
                let watchlist_id = rng.range_i64(1, max_member);
                sqlx::query("INSERT OR IGNORE INTO lineup_watchlists (lineup_id, watchlist_id) VALUES (?, ?)")
                    .bind(lineup_id)
                    .bind(watchlist_id)
                    .execute(&mut *transaction)
                    .await?;
            }
        }
    }
    let total_lineups: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM lineups").fetch_one(&mut *transaction).await?;
    Ok(total_lineups)
}

async fn seed_items(transaction: &mut SqliteConnection, config: SeedConfig, now: DateTime<Utc>) -> Result<i64> {
    let added_pool: Vec<String> =
        (0..1500_i64).map(|days| (now - ChronoDuration::days(days)).format("%Y-%m-%d %H:%M:%S").to_string()).collect();
    let author_pool: Vec<String> = (1..=200_i64).map(|idx| format!("[\"Author {idx}\"]")).collect();
    let writer_pool: Vec<String> = (1..=150_i64).map(|idx| format!("[\"Writer {idx}\"]")).collect();

    let insert_sql = "INSERT INTO watchlist_items \
        (watchlist_id, tmdb_id, source, media_type, title, is_watched, authors, added_at, \
         vote_average, parent_id, parent_title, episode, poster_path, release_date, season, runtime, custom_rank) \
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)";
    let mut total_items = 0_i64;

    // Watchlist 1: Mega Release Franchise (default 100,000 movies)
    for index in 1..=config.mega_release_items {
        let year = 1950 + ((index * 76) / config.mega_release_items.max(1));
        let release_date =
            (index % 250 != 0).then(|| format!("{year:04}-{:02}-{:02}", (index % 12) + 1, (index % 28) + 1));
        let watched = if index <= (config.mega_release_items * 56) / 100 {
            i64::from(index % 40 != 0)
        } else {
            i64::from((index % 15) <= 2)
        };
        let title = if index % 500 == 0 {
            format!("Starlight Odyssey {index}")
        } else {
            format!("{} {} Part {index}", ADJECTIVES[(index as usize) & 31], NOUNS[((index / 3) as usize) & 31])
        };
        let added = &added_pool[((index as usize) * 17) % added_pool.len()];
        let poster = POSTERS[(index as usize) % POSTERS.len()];
        let vote = 5.5 + ((index % 40) as f64) * 0.1;
        sqlx::query(insert_sql)
            .bind(1_i64)
            .bind(format!("m1-{index}"))
            .bind("tmdb")
            .bind("movie")
            .bind(title)
            .bind(watched)
            .bind(Option::<&str>::None)
            .bind(added)
            .bind(vote)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(poster)
            .bind(release_date)
            .bind(Option::<i64>::None)
            .bind(90 + (index % 70))
            .bind(Option::<i64>::None)
            .execute(&mut *transaction)
            .await?;
        total_items += 1;
    }

    // Watchlist 2: Mega Custom Anthology (default 100,000 books with dense custom_rank)
    for index in 1..=config.mega_custom_items {
        let year = 1975 + (index % 51);
        let release_date = format!("{year:04}-{:02}-{:02}", (index % 12) + 1, (index % 28) + 1);
        let watched = i64::from(
            (index <= (config.mega_custom_items * 48) / 100 && index % 30 != 0)
                || (index > (config.mega_custom_items * 48) / 100 && index % 10 == 0),
        );
        let title = format!(
            "Anthology Entry #{index:06} - {} {}",
            ADJECTIVES[(index as usize) & 31],
            NOUNS[((index / 5) as usize) & 31]
        );
        let added = &added_pool[((index as usize) * 13) % added_pool.len()];
        let authors = &author_pool[(index as usize) % author_pool.len()];
        let poster = POSTERS[((index as usize) + 3) % POSTERS.len()];
        sqlx::query(insert_sql)
            .bind(2_i64)
            .bind(format!("b2-{index}"))
            .bind("google_books")
            .bind("book")
            .bind(title)
            .bind(watched)
            .bind(authors)
            .bind(added)
            .bind(6.0 + ((index % 35) as f64) * 0.1)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(poster)
            .bind(release_date)
            .bind(Option::<i64>::None)
            .bind(240 + (index % 300))
            .bind(index)
            .execute(&mut *transaction)
            .await?;
        total_items += 1;
    }

    // Watchlist 3: Mostly Watched Archive (default 80,000 items, 79,000 watched)
    for index in 1..=config.mostly_watched_items {
        let year = 1950 + ((index * 76) / config.mostly_watched_items.max(1));
        let release_date = format!("{year:04}-{:02}-{:02}", (index % 12) + 1, (index % 28) + 1);
        let watched = i64::from(index <= config.mostly_watched_cutoff);
        let title = format!("Archive Classic #{index:06} {}", NOUNS[(index as usize) & 31]);
        let added = &added_pool[((index as usize) * 19) % added_pool.len()];
        let poster = POSTERS[((index as usize) + 5) % POSTERS.len()];
        sqlx::query(insert_sql)
            .bind(3_i64)
            .bind(format!("m3-{index}"))
            .bind("tmdb")
            .bind("movie")
            .bind(title)
            .bind(watched)
            .bind(Option::<&str>::None)
            .bind(added)
            .bind(6.2 + ((index % 30) as f64) * 0.1)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(poster)
            .bind(release_date)
            .bind(Option::<i64>::None)
            .bind(105 + (index % 50))
            .bind(Option::<i64>::None)
            .execute(&mut *transaction)
            .await?;
        total_items += 1;
    }

    // Watchlist 4: Huge TV Universe (default 40,000 episodes across 100 series)
    for show_index in 1..=config.tv_shows {
        let parent_id = format!("tv-{show_index}");
        let parent_title = format!(
            "{} {} Series {show_index}",
            ADJECTIVES[(show_index as usize) & 31],
            NOUNS[(show_index as usize) & 31]
        );
        let poster = POSTERS[(show_index as usize) % POSTERS.len()];
        for episode_index in 1..=config.episodes_per_show {
            let season = ((episode_index - 1) / 20) + 1;
            let episode_in_season = ((episode_index - 1) % 20) + 1;
            let year = (2000 + (show_index % 20) + (season / 3)).min(2026);
            let release_date =
                format!("{year:04}-{:02}-{:02}", ((episode_index - 1) % 12) + 1, ((episode_index - 1) % 28) + 1);
            let watched =
                i64::from(show_index <= config.tv_shows / 2 || episode_index <= (config.episodes_per_show * 6) / 10);
            let title = format!("Episode {episode_in_season}: {}", NOUNS[((episode_index + show_index) as usize) & 31]);
            let added =
                &added_pool[((show_index * config.episodes_per_show + episode_index) as usize) % added_pool.len()];
            sqlx::query(insert_sql)
                .bind(4_i64)
                .bind(format!("ep4-{show_index}-{episode_index}"))
                .bind("tmdb")
                .bind("episode")
                .bind(title)
                .bind(watched)
                .bind(Option::<&str>::None)
                .bind(added)
                .bind(7.0 + ((episode_index % 25) as f64) * 0.1)
                .bind(&parent_id)
                .bind(&parent_title)
                .bind(episode_in_season.to_string())
                .bind(poster)
                .bind(release_date)
                .bind(season)
                .bind(45_i64)
                .bind(Option::<i64>::None)
                .execute(&mut *transaction)
                .await?;
            total_items += 1;
        }
    }

    // Watchlists 5..=paused_watchlists_end
    for watchlist_id in 5..=config.paused_watchlists_end {
        let (media_type, source) = MEDIA_SPECS[(watchlist_id as usize) % MEDIA_SPECS.len()];
        let is_custom = watchlist_id % 3 == 0;
        let (count, watched_cutoff) = if watchlist_id <= config.active_watchlists_end {
            (config.active_items_per_list, config.active_watched_cutoff)
        } else if watchlist_id <= config.completed_watchlists_end {
            (config.inactive_items_per_list, config.inactive_items_per_list)
        } else {
            (config.inactive_items_per_list, config.inactive_items_per_list / 2)
        };
        let has_parent = matches!(media_type, "episode" | "comic");
        let parent_id = has_parent.then(|| format!("p-{watchlist_id}"));
        let parent_title =
            has_parent.then(|| format!("{} Saga #{watchlist_id}", ADJECTIVES[(watchlist_id as usize) & 31]));
        let authors = (media_type == "book").then(|| writer_pool[(watchlist_id as usize) % writer_pool.len()].as_str());
        let runtime = match media_type {
            "movie" => 110_i64,
            "episode" => 42,
            "game" => 600,
            _ => 300,
        };
        let poster = POSTERS[(watchlist_id as usize) % POSTERS.len()];
        for ordinal in 1..=count {
            let year = 1990 + ((watchlist_id + ordinal) % 37);
            let release_date =
                format!("{year:04}-{:02}-{:02}", ((watchlist_id + ordinal) % 12) + 1, (ordinal % 28) + 1);
            let watched = i64::from(ordinal <= watched_cutoff);
            let title = format!(
                "{} {} {ordinal}",
                ADJECTIVES[((watchlist_id + ordinal) as usize) & 31],
                NOUNS[((watchlist_id * 3 + ordinal) as usize) & 31]
            );
            let added = &added_pool[((watchlist_id * 31 + ordinal * 7) as usize) % added_pool.len()];
            let season = (media_type == "episode").then(|| ((ordinal - 1) / 12) + 1);
            let episode = has_parent.then(|| (((ordinal - 1) % 12) + 1).to_string());
            let custom_rank = is_custom.then_some(ordinal);
            sqlx::query(insert_sql)
                .bind(watchlist_id)
                .bind(format!("w{watchlist_id}-{ordinal}"))
                .bind(source)
                .bind(media_type)
                .bind(title)
                .bind(watched)
                .bind(authors)
                .bind(added)
                .bind(6.0 + (((watchlist_id + ordinal) % 35) as f64) * 0.1)
                .bind(parent_id.as_deref())
                .bind(parent_title.as_deref())
                .bind(episode)
                .bind(poster)
                .bind(release_date)
                .bind(season)
                .bind(runtime)
                .bind(custom_rank)
                .execute(&mut *transaction)
                .await?;
            total_items += 1;
        }
    }

    Ok(total_items)
}

async fn seed_consumption_events(transaction: &mut SqliteConnection, config: SeedConfig) -> Result<i64> {
    let event_sql = "INSERT INTO consumption_events \
        (event_type, recorded_at, occurred_at, compensates_event_id, watchlist_id, watchlist_name, \
         item_id, canonical_work_key, source, external_id, media_type, title, parent_id, parent_title, \
         season, episode, poster_path, release_date, vote_average, runtime, authors, item_added_at, watchlist_total_items) \
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)";

    let watched_rows = sqlx::query(
        "SELECT wi.id, wi.watchlist_id, w.name, wi.source, wi.tmdb_id, wi.media_type, wi.title, \
                wi.parent_id, wi.parent_title, wi.season, wi.episode, wi.poster_path, \
                wi.release_date, wi.vote_average, wi.runtime, wi.authors, wi.added_at \
         FROM watchlist_items wi \
         JOIN watchlists w ON w.id = wi.watchlist_id \
         WHERE wi.is_watched = 1 \
         LIMIT ?",
    )
    .bind(config.watched_events_limit)
    .fetch_all(&mut *transaction)
    .await?;

    let mut total_events = 0_i64;
    for (index, row) in watched_rows.iter().enumerate() {
        let index_i64 = index as i64;
        let (year, day_of_year) = if index_i64 < config.watched_events_current_year {
            (2026_i32, (index_i64 * 37) % 355)
        } else {
            ((2020 + (index_i64 % 6)) as i32, (index_i64 * 41) % 365)
        };
        let occurred = Utc.with_ymd_and_hms(year, 1, 1, 0, 0, 0).single().context("valid event year")?
            + ChronoDuration::days(day_of_year)
            + ChronoDuration::hours(index_i64 % 24)
            + ChronoDuration::minutes((index_i64 * 7) % 60)
            + ChronoDuration::seconds((index_i64 * 13) % 60);
        let occurred_text = occurred.format("%Y-%m-%dT%H:%M:%S.000Z").to_string();
        let source: String = row.try_get(3)?;
        let external_id: String = row.try_get(4)?;
        let media_type: String = row.try_get(5)?;
        let work_key = format!("{source}:{media_type}:{external_id}");
        sqlx::query(event_sql)
            .bind("item_watched")
            .bind(&occurred_text)
            .bind(&occurred_text)
            .bind(Option::<i64>::None)
            .bind(row.try_get::<i64, _>(1)?)
            .bind(row.try_get::<String, _>(2)?)
            .bind(row.try_get::<i64, _>(0)?)
            .bind(work_key)
            .bind(source)
            .bind(external_id)
            .bind(media_type)
            .bind(row.try_get::<String, _>(6)?)
            .bind(row.try_get::<Option<String>, _>(7)?)
            .bind(row.try_get::<Option<String>, _>(8)?)
            .bind(row.try_get::<Option<i64>, _>(9)?)
            .bind(row.try_get::<Option<String>, _>(10)?)
            .bind(row.try_get::<Option<String>, _>(11)?)
            .bind(row.try_get::<Option<String>, _>(12)?)
            .bind(row.try_get::<Option<f64>, _>(13)?)
            .bind(row.try_get::<Option<i64>, _>(14)?)
            .bind(row.try_get::<Option<String>, _>(15)?)
            .bind(row.try_get::<Option<String>, _>(16)?)
            .bind(Option::<i64>::None)
            .execute(&mut *transaction)
            .await?;
        total_events += 1;
    }

    let current_year_lifecycle = (config.lifecycle_events * 35) / 100;
    for index in 0..config.lifecycle_events {
        let year = if index < current_year_lifecycle { 2026_i32 } else { (2020 + (index % 6)) as i32 };
        let occurred = Utc.with_ymd_and_hms(year, 1, 1, 0, 0, 0).single().context("valid lifecycle year")?
            + ChronoDuration::days((index * 29) % 350)
            + ChronoDuration::hours(index % 24);
        let occurred_text = occurred.format("%Y-%m-%dT%H:%M:%S.000Z").to_string();
        let watchlist_id = (index % config.active_watchlists_end.max(1)) + 1;
        let (event_type, total_items) = match index % 5 {
            0 => ("watchlist_completed", Some(config.inactive_items_per_list)),
            1 => ("watchlist_paused", None),
            _ => ("watchlist_skipped", None),
        };
        sqlx::query(event_sql)
            .bind(event_type)
            .bind(&occurred_text)
            .bind(&occurred_text)
            .bind(Option::<i64>::None)
            .bind(watchlist_id)
            .bind(format!("Watchlist #{watchlist_id}"))
            .bind(Option::<i64>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<i64>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<f64>::None)
            .bind(Option::<i64>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(total_items)
            .execute(&mut *transaction)
            .await?;
        total_events += 1;
    }

    for index in 1..=config.compensating_events {
        let occurred_text = "2026-06-15T12:00:00.000Z";
        sqlx::query(event_sql)
            .bind("item_unwatched")
            .bind(occurred_text)
            .bind(occurred_text)
            .bind(index * 10)
            .bind(1_i64)
            .bind("Mega Release Franchise")
            .bind(Option::<i64>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<i64>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<f64>::None)
            .bind(Option::<i64>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<&str>::None)
            .bind(Option::<i64>::None)
            .execute(&mut *transaction)
            .await?;
        total_events += 1;
    }

    Ok(total_events)
}

async fn ensure_migrated_schema(repo_root: &Path, database_path: &Path, no_build: bool) -> Result<()> {
    if database_path.is_file() {
        let options = SqliteConnectOptions::new().filename(database_path).read_only(true);
        if let Ok(pool) = SqlitePoolOptions::new().max_connections(1).connect_with(options).await {
            let has_table: Option<String> =
                sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'watchlists'")
                    .fetch_optional(&pool)
                    .await
                    .unwrap_or(None);
            pool.close().await;
            if has_table.is_some() {
                return Ok(());
            }
        }
    }

    let binary = ensure_janus_binary(repo_root, false, no_build)?;
    let port = reserve_free_port()?;
    let bind = format!("127.0.0.1:{port}");
    let url = format!("http://{bind}/health/ready");
    let log_path = std::env::temp_dir().join(format!("janus-bench-migrate-{}.log", std::process::id()));
    let db_str = database_path.to_string_lossy().into_owned();
    let pid =
        spawn_detached(&binary, &[], repo_root, &[("DATABASE_URL", &db_str), ("JANUS_V2_BIND", &bind)], &log_path)?;
    let http = reqwest::Client::new();
    let ready = wait_for_ready(
        "janus-v2 schema bootstrap",
        pid,
        &log_path,
        || async { http.get(&url).send().await.is_ok_and(|response| response.status().is_success()) },
        Duration::from_secs(30),
    )
    .await;
    let _ = stop_recorded_pid(Some(pid)).await;
    let _ = fs::remove_file(&log_path);
    ready
}

pub fn ensure_janus_binary(repo_root: &Path, release: bool, no_build: bool) -> Result<PathBuf> {
    let release_path = repo_root.join("target/release/janus-v2");
    let debug_path = repo_root.join("target/debug/janus-v2");
    if no_build {
        if release && release_path.is_file() {
            return Ok(release_path);
        }
        if !release && release_path.is_file() {
            return Ok(release_path);
        }
        if !release && debug_path.is_file() {
            return Ok(debug_path);
        }
    }
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let mut args = vec!["build", "--manifest-path", "Cargo.toml", "--locked", "--bin", "janus-v2"];
    if release {
        args.push("--release");
    }
    let status = Command::new(&cargo)
        .args(&args)
        .current_dir(repo_root)
        .stdout(Stdio::null())
        .status()
        .with_context(|| format!("running {cargo} build"))?;
    if !status.success() {
        bail!("cargo build failed with status {status}");
    }
    Ok(if release { release_path } else { debug_path })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stress_preset_is_default_and_exceeds_one_million_items() {
        assert_eq!(BenchScale::default(), BenchScale::Stress);
        let config = SeedConfig::for_scale(BenchScale::default());
        let expected_items = config.mega_release_items
            + config.mega_custom_items
            + config.mostly_watched_items
            + config.tv_shows * config.episodes_per_show
            + (config.active_watchlists_end - 4) * config.active_items_per_list
            + (config.paused_watchlists_end - config.active_watchlists_end) * config.inactive_items_per_list;
        assert_eq!(config.total_watchlists, 2500);
        assert_eq!(expected_items, 1_006_720);
        assert_eq!(config.watched_events_limit + config.lifecycle_events + config.compensating_events, 500_000);
    }

    #[tokio::test]
    async fn small_preset_populates_all_benchmark_tables_deterministically() {
        let path = std::env::temp_dir().join(format!("janus-xtask-bench-seed-{}.sqlite", std::process::id()));
        let _ = fs::remove_file(&path);
        let options = SqliteConnectOptions::new().filename(&path).create_if_missing(true);
        let pool = SqlitePoolOptions::new().max_connections(1).connect_with(options).await.unwrap();
        sqlx::query(
            "CREATE TABLE watchlists (id INTEGER PRIMARY KEY, name TEXT NOT NULL, description TEXT, created_at TEXT NOT NULL, item_order_mode TEXT NOT NULL, updated_at TEXT NOT NULL, last_watched_at TEXT, last_item_added_at TEXT, paused_at TEXT, rotation_entry_position TEXT);
             CREATE TABLE watchlist_items (id INTEGER PRIMARY KEY AUTOINCREMENT, watchlist_id INTEGER NOT NULL, tmdb_id TEXT NOT NULL, source TEXT NOT NULL, media_type TEXT NOT NULL, title TEXT NOT NULL, is_watched INTEGER NOT NULL, authors TEXT, added_at TEXT NOT NULL, vote_average REAL, parent_id TEXT, parent_title TEXT, episode TEXT, poster_path TEXT, release_date TEXT, season INTEGER, runtime INTEGER, custom_rank INTEGER);
             CREATE TABLE watchlist_revisions (watchlist_id INTEGER PRIMARY KEY, revision INTEGER NOT NULL);
             CREATE TABLE lineups (id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, system_key TEXT UNIQUE, name TEXT NOT NULL, enabled INTEGER NOT NULL, rank INTEGER NOT NULL);
             CREATE TABLE lineup_watchlists (lineup_id INTEGER NOT NULL, watchlist_id INTEGER NOT NULL, PRIMARY KEY (lineup_id, watchlist_id));
             CREATE TABLE consumption_events (id INTEGER PRIMARY KEY AUTOINCREMENT, event_type TEXT NOT NULL, recorded_at TEXT NOT NULL, occurred_at TEXT, compensates_event_id INTEGER, watchlist_id INTEGER NOT NULL, watchlist_name TEXT NOT NULL, item_id INTEGER, canonical_work_key TEXT, source TEXT, external_id TEXT, media_type TEXT, title TEXT, parent_id TEXT, parent_title TEXT, season INTEGER, episode TEXT, poster_path TEXT, release_date TEXT, vote_average REAL, runtime INTEGER, authors TEXT, item_added_at TEXT, watchlist_total_items INTEGER);
             CREATE TABLE annual_wrapped_snapshots (year INTEGER PRIMARY KEY, payload TEXT NOT NULL);",
        )
        .execute(&pool)
        .await
        .unwrap();

        let mut connection = pool.acquire().await.unwrap();
        let config = SeedConfig::for_scale(BenchScale::Small);
        let summary =
            populate_in_transaction(&mut connection, config, &path, BenchScale::Small, Instant::now()).await.unwrap();
        assert_eq!(summary.watchlists, 18);
        assert_eq!(summary.lineups, 9);
        assert_eq!(summary.items, 120 + 120 + 80 + 80 + 8 * 24 + 4 * 12);
        assert_eq!(summary.consumption_events, 200 + 20 + 5);
        drop(connection);
        pool.close().await;
        let _ = fs::remove_file(&path);
    }
}
