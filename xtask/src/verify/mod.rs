pub mod aria;
pub mod cdp;
pub mod drive;
pub mod lifecycle;
pub mod process;
pub mod sqlite;
pub mod state;

use anyhow::{Result, bail};
use clap::Subcommand;
use std::path::{Path, PathBuf};

#[derive(Debug, Subcommand)]
pub enum VerifyCommand {
    /// Start an isolated Janus v2 instance with a disposable SQLite database.
    Launch {
        #[arg(long)]
        run_id: Option<String>,
        #[arg(long)]
        v2_port: Option<u16>,
        #[arg(long)]
        empty_db: bool,
        #[arg(long)]
        no_build: bool,
        #[arg(long)]
        evidence_dir: Option<PathBuf>,
    },
    /// Verify that a launched instance is healthy without mutating state.
    Doctor {
        #[arg(long)]
        run_id: Option<String>,
    },
    /// Drive a headless Chromium page via CDP and save transcript/ARIA/screenshot evidence.
    Drive {
        #[arg(long)]
        run_id: Option<String>,
        #[arg(long, default_value = "v2")]
        target: String,
        #[arg(long, default_value = "1280x800")]
        viewport: String,
        #[arg(long, default_value = "adhoc")]
        feature: String,
        #[arg(long)]
        evidence_name: Option<String>,
        #[arg(long)]
        steps_file: Option<PathBuf>,
        #[arg(long = "step")]
        steps: Vec<String>,
    },
    /// Issue an HTTP/JSON/MCP request against the running instance.
    Http {
        #[arg(long)]
        run_id: Option<String>,
        #[arg(long, default_value = "v2")]
        target: String,
        #[arg(long, default_value = "GET")]
        method: String,
        #[arg(long = "header")]
        headers: Vec<String>,
        #[arg(long)]
        body: Option<String>,
        #[arg(long)]
        save: Option<String>,
        #[arg(default_value = "/")]
        path: String,
    },
    /// Run a read-only SELECT, PRAGMA, or WITH query against the disposable SQLite database.
    Db {
        #[arg(long)]
        run_id: Option<String>,
        #[arg(long)]
        save: Option<String>,
        query: String,
    },
    /// Stop the launched process group and remove disposable runtime files (preserving evidence).
    Cleanup {
        #[arg(long)]
        run_id: Option<String>,
    },
}

pub async fn run(repo_root: &Path, command: VerifyCommand) -> Result<()> {
    match command {
        VerifyCommand::Launch {
            run_id,
            v2_port,
            empty_db,
            no_build,
            evidence_dir,
        } => {
            let output = lifecycle::launch(
                repo_root,
                lifecycle::LaunchOptions {
                    run_id,
                    v2_port,
                    empty_db,
                    no_build,
                    evidence_dir,
                },
            )
            .await?;
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
        VerifyCommand::Doctor { run_id } => {
            let (output, ok) = lifecycle::doctor(repo_root, run_id.as_deref()).await?;
            println!("{}", serde_json::to_string_pretty(&output)?);
            if !ok {
                bail!("Doctor checks failed.");
            }
        }
        VerifyCommand::Drive {
            run_id,
            target,
            viewport,
            feature,
            evidence_name,
            steps_file,
            steps,
        } => {
            let output = drive::drive(drive::DriveOptions {
                run_id,
                target,
                viewport,
                feature,
                evidence_name,
                steps_file,
                inline_steps: steps,
            })
            .await?;
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
        VerifyCommand::Http {
            run_id,
            target,
            method,
            headers,
            body,
            save,
            path,
        } => {
            let output = lifecycle::http_request(lifecycle::HttpOptions {
                run_id,
                target,
                method,
                headers,
                body,
                save,
                path,
            })
            .await?;
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
        VerifyCommand::Db {
            run_id,
            save,
            query,
        } => {
            let output = lifecycle::query_database(lifecycle::DbOptions {
                run_id,
                save,
                query,
            })
            .await?;
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
        VerifyCommand::Cleanup { run_id } => {
            let output = lifecycle::cleanup(run_id.as_deref()).await?;
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
    }
    Ok(())
}
