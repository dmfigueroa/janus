#![cfg_attr(not(test), warn(clippy::unwrap_used))]

mod bench;
mod checks;
mod hooks;
mod repo;
mod tools;
mod verify;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use std::{path::Path, process::Command};

#[derive(Debug, Parser)]
#[command(name = "xtask", about = "Hermetic Rust developer and CI tasks for Janus")]
struct Cli {
    #[command(subcommand)]
    command: TaskCommand,
}

#[derive(Debug, Subcommand)]
enum TaskCommand {
    /// Run standalone oxlint and all architectural fitness checks (JS AST, templates, CSS, Rust).
    Lint,
    /// Format (or check formatting of) Rust, JS, CSS, JSON, and Markdown files.
    Fmt {
        /// Check formatting without writing changes.
        #[arg(long)]
        check: bool,
    },
    /// Configure worktree-safe git hooks (core.hooksPath) and prefetch pinned tools.
    Setup,
    /// Run git hook checks on staged or repository files.
    Hook {
        #[command(subcommand)]
        hook: hooks::HookCommand,
    },
    /// Launch, inspect, drive, and tear down isolated Janus verification instances.
    Verify {
        #[command(subcommand)]
        command: verify::VerifyCommand,
    },
    /// Seed the default 1M+ item stress dataset and run real-browser performance benchmarks.
    Bench {
        #[command(subcommand)]
        command: bench::BenchCommand,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let repo_root = repo::root();

    match cli.command {
        TaskCommand::Lint => run_lint(&repo_root).await,
        TaskCommand::Fmt { check } => run_fmt(&repo_root, check).await,
        TaskCommand::Setup => hooks::setup(&repo_root).await,
        TaskCommand::Hook { hook } => hooks::run_hook(&repo_root, hook).await,
        TaskCommand::Verify { command } => verify::run(&repo_root, command).await,
        TaskCommand::Bench { command } => bench::run_command(&repo_root, command).await,
    }
}

async fn run_lint(repo_root: &Path) -> Result<()> {
    tools::run_tool(tools::Tool::Oxlint, &["--config", ".oxlintrc.json", "."], repo_root).await?;
    checks::run_all_fitness_checks(repo_root)
}

async fn run_fmt(repo_root: &Path, check: bool) -> Result<()> {
    let oxfmt_flag = if check { "--check" } else { "--write" };
    tools::run_tool(tools::Tool::Oxfmt, &[".", oxfmt_flag], repo_root).await?;

    let mut cargo_args = vec!["fmt", "--all", "--manifest-path", "Cargo.toml"];
    if check {
        cargo_args.extend(["--", "--check"]);
    }
    let status =
        Command::new("cargo").args(&cargo_args).current_dir(repo_root).status().context("running cargo fmt")?;
    if !status.success() {
        bail!("cargo fmt failed with status {status}");
    }
    Ok(())
}
