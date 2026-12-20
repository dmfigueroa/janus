use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

const RUNTIME_PREFIX: &str = "janus-verify-";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunState {
    pub run_id: String,
    pub git_head: String,
    pub started_at: String,
    pub runtime_directory: String,
    pub evidence_directory: String,
    pub database_path: String,
    pub v2_url: Option<String>,
    pub v2_pid: Option<u32>,
    pub v2_log: Option<String>,
}

pub fn sanitize_run_id(raw_run_id: &str) -> Result<String> {
    if raw_run_id.is_empty()
        || !raw_run_id.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
        })
    {
        bail!(
            "Invalid run ID \"{raw_run_id}\". Use letters, numbers, dots, underscores, or hyphens."
        );
    }
    Ok(raw_run_id.to_owned())
}

pub fn default_run_id() -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    format!("{millis:x}-{}", std::process::id())
}

pub fn resolve_run_id(explicit: Option<&str>) -> Result<String> {
    if let Some(id) = explicit
        && !id.is_empty()
    {
        return sanitize_run_id(id);
    }
    if let Ok(env_id) = env::var("JANUS_VERIFY_RUN_ID")
        && !env_id.is_empty()
    {
        return sanitize_run_id(&env_id);
    }
    bail!("Missing --run-id <id> (or JANUS_VERIFY_RUN_ID environment variable).")
}

pub fn runtime_directory_for(run_id: &str) -> Result<PathBuf> {
    let sanitized = sanitize_run_id(run_id)?;
    Ok(env::temp_dir().join(format!("{RUNTIME_PREFIX}{sanitized}")))
}

pub fn evidence_directory_for(run_id: &str, override_directory: Option<&Path>) -> Result<PathBuf> {
    if let Some(directory) = override_directory {
        return Ok(if directory.is_absolute() {
            directory.to_path_buf()
        } else {
            env::current_dir()
                .context("reading current directory")?
                .join(directory)
        });
    }
    let sanitized = sanitize_run_id(run_id)?;
    Ok(env::temp_dir()
        .join("janus-verify-evidence")
        .join(sanitized))
}

pub fn state_path_for(run_id: &str) -> Result<PathBuf> {
    Ok(runtime_directory_for(run_id)?.join("state.json"))
}

pub fn read_state(run_id: &str) -> Result<RunState> {
    let path = state_path_for(run_id)?;
    if !path.is_file() {
        bail!(
            "No active verification run found for \"{run_id}\" ({} missing).",
            path.display()
        );
    }
    let text = fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
}

pub fn write_state(state: &RunState) -> Result<()> {
    fs::create_dir_all(&state.runtime_directory)
        .with_context(|| format!("creating {}", state.runtime_directory))?;
    let path = state_path_for(&state.run_id)?;
    let mut json = serde_json::to_string_pretty(state)?;
    json.push('\n');
    fs::write(&path, json).with_context(|| format!("writing {}", path.display()))
}

pub fn current_git_head(repo_root: &Path) -> Result<String> {
    let output = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(repo_root)
        .output()
        .context("running git rev-parse HEAD")?;
    if !output.status.success() {
        bail!("git rev-parse HEAD failed with status {}", output.status);
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

pub fn find_chromium() -> Option<PathBuf> {
    for variable in ["CHROME_BINARY", "PLAYWRIGHT_CHROMIUM"] {
        if let Ok(path) = env::var(variable)
            && !path.trim().is_empty()
        {
            return Some(PathBuf::from(path));
        }
    }
    if let Some(cached) = cached_playwright_chromium() {
        return Some(cached);
    }
    for candidate in ["chromium", "chromium-browser", "google-chrome", "chrome"] {
        if let Some(found) = find_on_path(candidate) {
            return Some(found);
        }
    }
    None
}

fn cached_playwright_chromium() -> Option<PathBuf> {
    let home = env::var_os("HOME")?;
    let cache = PathBuf::from(home).join(".cache/ms-playwright");
    let mut versions: Vec<String> = fs::read_dir(&cache)
        .ok()?
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.starts_with("chromium-"))
        .collect();
    versions.sort();
    versions.reverse();
    for version in versions {
        for sub in ["chrome-linux64/chrome", "chrome-linux/chrome"] {
            let candidate = cache.join(&version).join(sub);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn find_on_path(binary_name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for directory in env::split_paths(&path_var) {
        let candidate = directory.join(binary_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_run_id_accepts_safe_tokens_and_rejects_path_traversal() {
        assert_eq!(sanitize_run_id("demo_1.2-a").unwrap(), "demo_1.2-a");
        assert!(sanitize_run_id("../escape").is_err());
        assert!(sanitize_run_id("bad id").is_err());
        assert!(sanitize_run_id("").is_err());
    }
}
