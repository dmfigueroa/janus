use crate::verify::{
    process::{
        is_process_alive, matches_process_owner, reserve_free_port, spawn_detached,
        stop_recorded_pid, wait_for_ready,
    },
    sqlite::{database_counts, query_rows},
    state::{
        RunState, current_git_head, default_run_id, evidence_directory_for, find_chromium,
        read_state, resolve_run_id, runtime_directory_for, sanitize_run_id, write_state,
    },
};
use anyhow::{Context, Result, bail};
use chrono::SecondsFormat;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::{Map, Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use walkdir::WalkDir;

pub struct LaunchOptions {
    pub run_id: Option<String>,
    pub v2_port: Option<u16>,
    pub empty_db: bool,
    pub no_build: bool,
    pub evidence_dir: Option<PathBuf>,
}

pub struct HttpOptions {
    pub run_id: Option<String>,
    pub target: String,
    pub method: String,
    pub headers: Vec<String>,
    pub body: Option<String>,
    pub save: Option<String>,
    pub path: String,
}

pub struct DbOptions {
    pub run_id: Option<String>,
    pub save: Option<String>,
    pub query: String,
}

pub async fn launch(repo_root: &Path, options: LaunchOptions) -> Result<Value> {
    let run_id = match options.run_id.as_deref() {
        Some(raw) => sanitize_run_id(raw)?,
        None => default_run_id(),
    };
    let runtime_directory = runtime_directory_for(&run_id)?;
    let evidence_directory = evidence_directory_for(&run_id, options.evidence_dir.as_deref())?;
    fs::create_dir_all(&runtime_directory)
        .with_context(|| format!("creating {}", runtime_directory.display()))?;
    fs::create_dir_all(&evidence_directory)
        .with_context(|| format!("creating {}", evidence_directory.display()))?;

    let mut state = RunState {
        run_id: run_id.clone(),
        git_head: current_git_head(repo_root)?,
        started_at: chrono::Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
        runtime_directory: runtime_directory.to_string_lossy().into_owned(),
        evidence_directory: evidence_directory.to_string_lossy().into_owned(),
        database_path: runtime_directory
            .join("janus.sqlite")
            .to_string_lossy()
            .into_owned(),
        v2_url: None,
        v2_pid: None,
        v2_log: None,
    };

    let result = start_v2(repo_root, &mut state, &options).await;
    if let Err(error) = result {
        stop_recorded_pid(state.v2_pid).await;
        let _ = fs::remove_dir_all(&runtime_directory);
        return Err(error);
    }

    write_state(&state)?;
    Ok(serde_json::to_value(&state)?)
}

async fn start_v2(repo_root: &Path, state: &mut RunState, options: &LaunchOptions) -> Result<()> {
    let binary_path = ensure_v2_binary(repo_root, options.no_build)?;
    let port = match options.v2_port {
        Some(port) => port,
        None => reserve_free_port()?,
    };
    let bind = format!("127.0.0.1:{port}");
    let url = format!("http://{bind}");
    let log_path = PathBuf::from(&state.runtime_directory).join("v2.log");

    let mut env_vars = vec![
        ("DATABASE_URL", state.database_path.as_str()),
        ("JANUS_V2_BIND", bind.as_str()),
    ];
    if !options.empty_db {
        env_vars.push(("SEED_ON_STARTUP", "true"));
    }

    let pid = spawn_detached(&binary_path, &[], repo_root, &env_vars, &log_path)?;
    state.v2_url = Some(url.clone());
    state.v2_pid = Some(pid);
    state.v2_log = Some(log_path.to_string_lossy().into_owned());

    let http = reqwest::Client::new();
    wait_for_ready(
        "janus-v2",
        pid,
        &log_path,
        || check_v2_ready(&http, &url),
        Duration::from_secs(30),
    )
    .await
}

fn ensure_v2_binary(repo_root: &Path, skip_build: bool) -> Result<PathBuf> {
    let binary_path = repo_root.join("target/debug/janus-v2");
    if skip_build && binary_path.is_file() {
        return Ok(binary_path);
    }
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let status = Command::new(&cargo)
        .args(["build", "--manifest-path", "Cargo.toml", "--locked"])
        .current_dir(repo_root)
        .stdout(Stdio::null())
        .status()
        .with_context(|| format!("running {cargo} build"))?;
    if !status.success() {
        bail!("cargo build failed with status {status}");
    }
    Ok(binary_path)
}

async fn check_v2_ready(http: &reqwest::Client, base_url: &str) -> bool {
    let ready_ok = match http.get(format!("{base_url}/health/ready")).send().await {
        Ok(response) if response.status().is_success() => response
            .text()
            .await
            .is_ok_and(|body| body.contains("Database compatibility validated")),
        _ => false,
    };
    if !ready_ok {
        return false;
    }
    http.get(format!("{base_url}/watchlists"))
        .header("Accept", "application/json")
        .send()
        .await
        .is_ok_and(|response| response.status().is_success())
}

pub async fn doctor(repo_root: &Path, explicit_run_id: Option<&str>) -> Result<(Value, bool)> {
    let run_id = resolve_run_id(explicit_run_id)?;
    let state = read_state(&run_id)?;
    let head = current_git_head(repo_root)?;
    let git_matches = head == state.git_head;

    let v2 = check_service(
        state.v2_url.as_deref(),
        state.v2_pid,
        "janus-v2",
        "/health/ready",
        "Database compatibility validated",
    )
    .await;
    let v2_ok = v2.get("ok").and_then(Value::as_bool).unwrap_or(false);

    let database = match database_counts(Path::new(&state.database_path)).await {
        Ok((watchlists, items)) => json!({
            "ok": true,
            "databasePath": state.database_path,
            "watchlists": watchlists,
            "items": items,
        }),
        Err(error) => json!({
            "ok": false,
            "error": error.to_string(),
        }),
    };
    let db_ok = database.get("ok").and_then(Value::as_bool).unwrap_or(false);

    let chromium_path = find_chromium();
    let chromium_ok = chromium_path.as_ref().is_some_and(|path| path.is_file());
    let chromium = json!({
        "ok": chromium_ok,
        "executablePath": chromium_path.map(|path| path.to_string_lossy().into_owned()),
    });

    let ok = git_matches && v2_ok && db_ok && chromium_ok;
    let payload = json!({
        "ok": ok,
        "runId": run_id,
        "git": {
            "ok": git_matches,
            "launchedHead": state.git_head,
            "currentHead": head,
        },
        "v2": v2,
        "database": database,
        "chromium": chromium,
        "evidenceDirectory": state.evidence_directory,
    });
    Ok((payload, ok))
}

async fn check_service(
    url: Option<&str>,
    pid: Option<u32>,
    expected_token: &str,
    probe_path: &str,
    expected_substring: &str,
) -> Value {
    let Some(url) = url else {
        return json!({ "enabled": false, "ok": true });
    };
    let Some(pid) = pid else {
        return json!({
            "enabled": true,
            "ok": false,
            "pid": null,
            "alive": false,
            "ownerMatches": false,
            "url": url,
            "httpStatus": 0
        });
    };
    if !is_process_alive(pid) {
        return json!({
            "enabled": true,
            "ok": false,
            "pid": pid,
            "alive": false,
            "ownerMatches": false,
            "url": url,
            "httpStatus": 0
        });
    }
    let owner_matches = matches_process_owner(pid, expected_token);
    let (http_ok, status) = match reqwest::Client::new()
        .get(format!("{url}{probe_path}"))
        .send()
        .await
    {
        Ok(response) => {
            let status = response.status().as_u16();
            let ok = response.status().is_success()
                && response
                    .text()
                    .await
                    .is_ok_and(|body| body.contains(expected_substring));
            (ok, status)
        }
        Err(_) => (false, 0),
    };
    json!({
        "enabled": true,
        "ok": owner_matches && http_ok,
        "pid": pid,
        "alive": true,
        "ownerMatches": owner_matches,
        "url": url,
        "httpStatus": status
    })
}

pub async fn http_request(options: HttpOptions) -> Result<Value> {
    let run_id = resolve_run_id(options.run_id.as_deref())?;
    let state = read_state(&run_id)?;
    let base_url = match options.target.as_str() {
        "v2" => state.v2_url.clone(),
        _ => None,
    }
    .with_context(|| format!("Target \"{}\" is not running.", options.target))?;
    let destination = url::Url::parse(&base_url)?.join(&options.path)?.to_string();

    let method: reqwest::Method = options
        .method
        .to_ascii_uppercase()
        .parse()
        .with_context(|| format!("invalid HTTP method \"{}\"", options.method))?;
    let mut header_map = HeaderMap::new();
    for entry in &options.headers {
        let (name, value) = entry
            .split_once(':')
            .with_context(|| format!("Invalid --header \"{entry}\". Expected \"Name: Value\"."))?;
        let header_name = HeaderName::from_bytes(name.trim().as_bytes())
            .with_context(|| format!("Invalid header name \"{name}\""))?;
        let header_value = HeaderValue::from_str(value.trim())
            .with_context(|| format!("Invalid header value for \"{name}\""))?;
        header_map.insert(header_name, header_value);
    }

    let mut request = reqwest::Client::new()
        .request(method.clone(), &destination)
        .headers(header_map);
    if let Some(body) = options.body {
        request = request.body(body);
    }
    let response = request
        .send()
        .await
        .with_context(|| format!("requesting {destination}"))?;
    let status = response.status().as_u16();
    let ok = response.status().is_success();
    let mut headers = Map::new();
    for (name, value) in response.headers() {
        headers.insert(
            name.as_str().to_owned(),
            Value::String(value.to_str().unwrap_or_default().to_owned()),
        );
    }
    let body = response.text().await.context("reading response body")?;

    let payload = json!({
        "url": destination,
        "method": method.as_str(),
        "status": status,
        "ok": ok,
        "headers": headers,
        "body": body,
    });
    attach_saved_path(&state.evidence_directory, options.save.as_deref(), payload)
}

pub async fn query_database(options: DbOptions) -> Result<Value> {
    let run_id = resolve_run_id(options.run_id.as_deref())?;
    let state = read_state(&run_id)?;
    let rows = query_rows(Path::new(&state.database_path), &options.query).await?;
    let payload = json!({
        "runId": run_id,
        "databasePath": state.database_path,
        "query": options.query,
        "rowCount": rows.len(),
        "rows": rows,
    });
    attach_saved_path(&state.evidence_directory, options.save.as_deref(), payload)
}

pub async fn cleanup(explicit_run_id: Option<&str>) -> Result<Value> {
    let run_id = resolve_run_id(explicit_run_id)?;
    let state = read_state(&run_id)?;
    let stopped_pid = if stop_recorded_pid(state.v2_pid).await {
        state.v2_pid
    } else {
        None
    };
    let runtime_path = Path::new(&state.runtime_directory);
    if runtime_path.exists() {
        fs::remove_dir_all(runtime_path)
            .with_context(|| format!("removing {}", runtime_path.display()))?;
    }
    let preserved_files = list_files_recursive(Path::new(&state.evidence_directory));
    Ok(json!({
        "runId": run_id,
        "stopped": { "v2Pid": stopped_pid },
        "removedRuntimeDirectory": state.runtime_directory,
        "preservedEvidenceDirectory": state.evidence_directory,
        "preservedEvidenceFiles": preserved_files,
    }))
}

fn attach_saved_path(
    evidence_directory: &str,
    relative_path: Option<&str>,
    mut payload: Value,
) -> Result<Value> {
    let Some(rel) = relative_path.filter(|value| !value.is_empty()) else {
        return Ok(payload);
    };
    let output_path = Path::new(evidence_directory).join(rel);
    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    let mut text = serde_json::to_string_pretty(&payload)?;
    text.push('\n');
    fs::write(&output_path, text).with_context(|| format!("writing {}", output_path.display()))?;
    payload["savedTo"] = Value::String(output_path.to_string_lossy().into_owned());
    Ok(payload)
}

fn list_files_recursive(directory: &Path) -> Vec<String> {
    if !directory.exists() {
        return Vec::new();
    }
    let mut files: Vec<String> = WalkDir::new(directory)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .map(|entry| entry.path().to_string_lossy().into_owned())
        .collect();
    files.sort();
    files
}
