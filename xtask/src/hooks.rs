use crate::{
    checks::{css, js_ast},
    repo::read_text,
    tools::{Tool, ensure_tool, run_tool},
};
use anyhow::{Context, Result, bail};
use clap::Subcommand;
use std::{path::Path, process::Command};

#[derive(Debug, Subcommand)]
pub enum HookCommand {
    /// Run staged-file checks before creating a commit.
    PreCommit,
    /// Run formatting checks before pushing.
    PrePush,
}

pub async fn setup(repo_root: &Path) -> Result<()> {
    configure_hooks_path(repo_root)?;
    let oxlint = ensure_tool(Tool::Oxlint).await?;
    let oxfmt = ensure_tool(Tool::Oxfmt).await?;
    println!("Configured core.hooksPath = .githooks");
    println!("Ready: {} ({})", Tool::Oxlint.name(), oxlint.display());
    println!("Ready: {} ({})", Tool::Oxfmt.name(), oxfmt.display());
    Ok(())
}

pub fn configure_hooks_path(repo_root: &Path) -> Result<()> {
    let status = Command::new("git")
        .args(["config", "core.hooksPath", ".githooks"])
        .current_dir(repo_root)
        .status()
        .context("running git config core.hooksPath .githooks")?;
    if !status.success() {
        bail!("git config core.hooksPath .githooks failed with status {status}");
    }
    Ok(())
}

pub async fn run_hook(repo_root: &Path, hook: HookCommand) -> Result<()> {
    match hook {
        HookCommand::PreCommit => run_pre_commit(repo_root).await,
        HookCommand::PrePush => run_pre_push(repo_root).await,
    }
}

async fn run_pre_commit(repo_root: &Path) -> Result<()> {
    let staged = staged_files(repo_root)?;
    if staged.is_empty() {
        return Ok(());
    }

    let dockerfiles: Vec<&str> = staged
        .iter()
        .map(String::as_str)
        .filter(|path| {
            path.rsplit('/')
                .next()
                .is_some_and(|name| name == "Dockerfile" || name.starts_with("Dockerfile."))
        })
        .collect();
    if !dockerfiles.is_empty() {
        let mut args = vec!["tools/lint-dockerfiles.sh"];
        args.extend(&dockerfiles);
        run_command(repo_root, "bash", &args)?;
    }

    let rust_files: Vec<&str> = staged
        .iter()
        .map(String::as_str)
        .filter(|path| path.ends_with(".rs"))
        .collect();
    if !rust_files.is_empty() {
        run_command(
            repo_root,
            "cargo",
            &[
                "fmt",
                "--all",
                "--manifest-path",
                "Cargo.toml",
                "--",
                "--check",
            ],
        )?;
        run_command(
            repo_root,
            "cargo",
            &["check", "--locked", "--manifest-path", "Cargo.toml"],
        )?;
        if rust_files.iter().any(|path| path.starts_with("xtask/")) {
            run_command(
                repo_root,
                "cargo",
                &[
                    "check",
                    "-p",
                    "xtask",
                    "--locked",
                    "--manifest-path",
                    "Cargo.toml",
                ],
            )?;
        }
    }

    let js_files: Vec<&str> = staged
        .iter()
        .map(String::as_str)
        .filter(|path| is_checked_js(path))
        .collect();
    if !js_files.is_empty() {
        let mut oxlint_args = vec!["--config", ".oxlintrc.json"];
        oxlint_args.extend(&js_files);
        run_tool(Tool::Oxlint, &oxlint_args, repo_root).await?;

        let mut violations = Vec::new();
        for file in &js_files {
            let source = read_text(&repo_root.join(file))?;
            if file.starts_with("static/") {
                violations.extend(js_ast::check_script_source(file, &source));
            }
            violations.extend(js_ast::check_parameter_destructuring(file, &source));
        }
        if !violations.is_empty() {
            for violation in &violations {
                eprintln!("{violation}");
            }
            bail!("Staged JS guardrail check failed.");
        }
    }

    let css_files: Vec<&str> = staged
        .iter()
        .map(String::as_str)
        .filter(|path| is_checked_css(path))
        .collect();
    if !css_files.is_empty() {
        let mut violations = Vec::new();
        for file in &css_files {
            let source = read_text(&repo_root.join(file))?;
            violations.extend(css::check_css_file(file, &source));
        }
        if !violations.is_empty() {
            for violation in &violations {
                eprintln!("{violation}");
            }
            bail!("Staged CSS lint failed.");
        }
    }

    let format_files: Vec<&str> = staged
        .iter()
        .map(String::as_str)
        .filter(|path| is_oxfmt_target(path))
        .collect();
    if !format_files.is_empty() {
        let mut oxfmt_args = vec!["--check", "--no-error-on-unmatched-pattern"];
        oxfmt_args.extend(&format_files);
        run_tool(Tool::Oxfmt, &oxfmt_args, repo_root).await?;
    }

    Ok(())
}

async fn run_pre_push(repo_root: &Path) -> Result<()> {
    run_tool(Tool::Oxfmt, &[".", "--check"], repo_root).await?;
    run_command(
        repo_root,
        "cargo",
        &[
            "fmt",
            "--all",
            "--manifest-path",
            "Cargo.toml",
            "--",
            "--check",
        ],
    )
}

fn staged_files(repo_root: &Path) -> Result<Vec<String>> {
    let output = Command::new("git")
        .args([
            "diff",
            "--cached",
            "--name-only",
            "--diff-filter=ACMR",
            "-z",
        ])
        .current_dir(repo_root)
        .output()
        .context("listing staged git files")?;
    if !output.status.success() {
        bail!("git diff --cached failed with status {}", output.status);
    }
    let files = output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|slice| !slice.is_empty())
        .map(|slice| String::from_utf8_lossy(slice).into_owned())
        .collect();
    Ok(files)
}

fn run_command(repo_root: &Path, program: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(program)
        .args(args)
        .current_dir(repo_root)
        .status()
        .with_context(|| format!("running {program} {}", args.join(" ")))?;
    if !status.success() {
        bail!("{program} {} failed with status {status}", args.join(" "));
    }
    Ok(())
}

fn is_checked_js(path: &str) -> bool {
    if path.starts_with("static/vendor/") || path.starts_with("target/") {
        return false;
    }
    path.ends_with(".js") || path.ends_with(".mjs") || path.ends_with(".cjs")
}

fn is_checked_css(path: &str) -> bool {
    path.starts_with("static/") && !path.starts_with("static/vendor/") && path.ends_with(".css")
}

fn is_oxfmt_target(path: &str) -> bool {
    if path.starts_with("static/vendor/")
        || path.starts_with("templates/")
        || path.starts_with("target/")
    {
        return false;
    }
    path.ends_with(".js")
        || path.ends_with(".mjs")
        || path.ends_with(".cjs")
        || path.ends_with(".json")
        || path.ends_with(".css")
        || path.ends_with(".html")
        || path.ends_with(".md")
}
