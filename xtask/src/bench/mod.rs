pub mod run;
pub mod seed;

use anyhow::Result;
use clap::{Subcommand, ValueEnum};
use std::path::{Path, PathBuf};

/// Dataset scale preset for `cargo xtask bench`. `Stress` (1M+ items) is always the default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum BenchScale {
    /// Full stress-test dataset: 2,500 watchlists, ~1,006,720 items, 65 lineups, 500,000 events (~580 MB).
    #[default]
    Stress,
    /// Tiny dataset for fast unit tests only; never use for performance benchmarks.
    Small,
}

#[derive(Debug, Subcommand)]
pub enum BenchCommand {
    /// Populate a SQLite database with the default 1M+ item stress-test dataset.
    Seed {
        /// Target SQLite file path (created and migrated automatically if missing).
        #[arg(default_value = "/tmp/janus-bench-stress.sqlite")]
        database_path: PathBuf,
        /// Dataset scale preset (defaults to `stress`: 2,500 watchlists, ~1M items, 500k events).
        #[arg(long, value_enum, default_value_t = BenchScale::Stress)]
        scale: BenchScale,
        /// Reuse an existing target/release/janus-v2 (or debug) binary when bootstrapping schema.
        #[arg(long)]
        no_build: bool,
    },
    /// Run the real headless Chromium benchmark suite against the default 1M+ item stress dataset.
    Run {
        /// Existing benchmark SQLite file to reuse (created and seeded with `stress` preset if missing).
        #[arg(long)]
        database_path: Option<PathBuf>,
        /// Dataset scale preset when seeding a fresh database (defaults to `stress`).
        #[arg(long, value_enum, default_value_t = BenchScale::Stress)]
        scale: BenchScale,
        /// Number of timed iterations per scenario (median reported).
        #[arg(long, default_value_t = 3)]
        iterations: usize,
        /// Optional path to write structured JSON benchmark results.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Reuse an existing target/release/janus-v2 binary instead of running `cargo build --release`.
        #[arg(long)]
        no_build: bool,
        /// Keep a newly created temporary benchmark database on disk after finishing.
        #[arg(long)]
        keep_database: bool,
    },
}

pub async fn run_command(repo_root: &Path, command: BenchCommand) -> Result<()> {
    match command {
        BenchCommand::Seed { database_path, scale, no_build } => {
            let summary = seed::seed_database(repo_root, &database_path, scale, no_build).await?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        BenchCommand::Run { database_path, scale, iterations, out, no_build, keep_database } => {
            run::run_browser_benchmark(
                repo_root,
                run::RunOptions {
                    database_path,
                    scale,
                    iterations: iterations.max(1),
                    output_path: out,
                    no_build,
                    keep_database,
                },
            )
            .await?;
        }
    }
    Ok(())
}
