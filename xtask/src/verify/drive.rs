use crate::verify::{
    aria::{find_role_backend_nodes, format_aria_snapshot, parse_role_target},
    cdp::CdpPage,
    state::{find_chromium, read_state, resolve_run_id},
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Clone, Debug)]
pub struct DriveOptions {
    pub run_id: Option<String>,
    pub target: String,
    pub viewport: String,
    pub feature: String,
    pub evidence_name: Option<String>,
    pub steps_file: Option<PathBuf>,
    pub inline_steps: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Step {
    op: String,
    path: Option<String>,
    target: Option<String>,
    value: Option<String>,
    key: Option<String>,
    state: Option<String>,
    text: Option<String>,
    contains: Option<String>,
    file: Option<String>,
    full_page: Option<bool>,
    timeout_ms: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CompletedStep {
    index: usize,
    op: String,
    url: String,
    result: Value,
}

struct DriveContext {
    page: CdpPage,
    base_url: String,
    feature_directory: PathBuf,
    artifacts: Vec<String>,
}

pub async fn drive(options: DriveOptions) -> Result<Value> {
    let run_id = resolve_run_id(options.run_id.as_deref())?;
    let state = read_state(&run_id)?;
    let (width, height) = parse_viewport(&options.viewport)?;
    let base_url = match options.target.as_str() {
        "v2" => state.v2_url.clone(),
        _ => None,
    }
    .with_context(|| {
        format!(
            "Target \"{}\" is not running in verification run \"{}\".",
            options.target, state.run_id
        )
    })?;

    let steps = read_steps(&options)?;
    let evidence_name = options
        .evidence_name
        .unwrap_or_else(|| options.target.clone());
    let feature_directory = PathBuf::from(&state.evidence_directory).join(&options.feature);
    let chromium = find_chromium().context(
        "Chromium executable not found. Set CHROME_BINARY/PLAYWRIGHT_CHROMIUM or install Chromium on PATH.",
    )?;

    let page = CdpPage::launch(&chromium, width, height).await?;
    let mut context = DriveContext {
        page,
        base_url: base_url.clone(),
        feature_directory: feature_directory.clone(),
        artifacts: Vec::new(),
    };

    match execute_steps(&mut context, &steps).await {
        Ok(completed_steps) => {
            let summary = json!({
                "ok": true,
                "runId": run_id,
                "target": options.target,
                "baseUrl": base_url,
                "viewport": { "width": width, "height": height },
                "feature": options.feature,
                "completedSteps": completed_steps,
                "artifacts": context.artifacts,
            });
            let transcript_path = write_transcript(
                &feature_directory,
                &format!("{evidence_name}.transcript.json"),
                &summary,
            )?;
            let mut output = summary;
            output["transcriptPath"] =
                Value::String(transcript_path.to_string_lossy().into_owned());
            Ok(output)
        }
        Err(error) => {
            let _ = capture_failure_artifacts(&mut context).await;
            let _ = write_transcript(
                &feature_directory,
                &format!("{evidence_name}.failure.json"),
                &json!({
                    "ok": false,
                    "runId": run_id,
                    "target": options.target,
                    "feature": options.feature,
                    "error": error.to_string(),
                    "artifacts": context.artifacts,
                }),
            );
            Err(error)
        }
    }
}

fn parse_viewport(raw: &str) -> Result<(u32, u32)> {
    let (width_text, height_text) = raw.split_once('x').with_context(|| {
        format!("Invalid --viewport \"{raw}\". Expected WIDTHxHEIGHT such as 1280x800.")
    })?;
    let width: u32 = width_text.parse().with_context(|| {
        format!("Invalid --viewport \"{raw}\". Expected WIDTHxHEIGHT such as 1280x800.")
    })?;
    let height: u32 = height_text.parse().with_context(|| {
        format!("Invalid --viewport \"{raw}\". Expected WIDTHxHEIGHT such as 1280x800.")
    })?;
    Ok((width, height))
}

fn read_steps(options: &DriveOptions) -> Result<Vec<Step>> {
    if let Some(path) = &options.steps_file {
        let content = fs::read_to_string(path)
            .with_context(|| format!("reading steps file {}", path.display()))?;
        return serde_json::from_str(&content).context("parsing --steps-file JSON");
    }
    if !options.inline_steps.is_empty() {
        return options
            .inline_steps
            .iter()
            .map(|entry| serde_json::from_str(entry).context("parsing --step JSON"))
            .collect();
    }
    let mut stdin_content = String::new();
    std::io::stdin()
        .read_to_string(&mut stdin_content)
        .context("reading steps from stdin")?;
    let trimmed = stdin_content.trim();
    if trimmed.is_empty() {
        bail!("Provide steps via --steps-file <path>, repeated --step '<json>', or JSON on stdin.");
    }
    serde_json::from_str(trimmed).context("parsing stdin JSON steps")
}

async fn execute_steps(context: &mut DriveContext, steps: &[Step]) -> Result<Vec<CompletedStep>> {
    let mut completed = Vec::with_capacity(steps.len());
    for (index, step) in steps.iter().enumerate() {
        let result = run_single_step(context, step, index).await?;
        let url = context.page.current_url().await?;
        completed.push(CompletedStep {
            index,
            op: step.op.clone(),
            url,
            result,
        });
    }
    Ok(completed)
}

async fn run_single_step(context: &mut DriveContext, step: &Step, index: usize) -> Result<Value> {
    let timeout = Duration::from_millis(step.timeout_ms.unwrap_or(10_000));
    match step.op.as_str() {
        "goto" => {
            let path = step.path.as_deref().unwrap_or("/");
            let base = url::Url::parse(&context.base_url)?;
            let destination = base.join(path)?.to_string();
            let url = context.page.navigate_and_wait_idle(&destination).await?;
            Ok(json!({ "url": url }))
        }
        "click" => {
            let target = step
                .target
                .as_deref()
                .context("click step missing target")?;
            let object_id = wait_for_element(&context.page, target, true, timeout).await?;
            let point = scroll_and_center(&context.page, &object_id, target).await?;
            context.page.dispatch_click(point.0, point.1).await?;
            Ok(json!({ "clicked": target }))
        }
        "fill" => {
            let target = step.target.as_deref().context("fill step missing target")?;
            let value = step.value.as_deref().unwrap_or("");
            let object_id = wait_for_element(&context.page, target, true, timeout).await?;
            context
                .page
                .call_on_object_value(
                    &object_id,
                    r#"function(val) {
                        this.scrollIntoView({ block: 'center', inline: 'center' });
                        this.focus();
                        const proto = Object.getPrototypeOf(this);
                        const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set;
                        if (setter) setter.call(this, val);
                        else this.value = val;
                        this.dispatchEvent(new Event('input', { bubbles: true }));
                        this.dispatchEvent(new Event('change', { bubbles: true }));
                    }"#,
                    vec![Value::String(value.to_owned())],
                )
                .await?;
            Ok(json!({ "filled": target, "value": value }))
        }
        "select" => {
            let target = step
                .target
                .as_deref()
                .context("select step missing target")?;
            let value = step.value.as_deref().unwrap_or("");
            let object_id = wait_for_element(&context.page, target, true, timeout).await?;
            let matched = context
                .page
                .call_on_object_value(
                    &object_id,
                    r#"function(val) {
                        const options = Array.from(this.options || []);
                        const match = options.find((opt) => opt.value === val || opt.textContent.trim() === val);
                        if (!match) return false;
                        this.value = match.value;
                        this.dispatchEvent(new Event('input', { bubbles: true }));
                        this.dispatchEvent(new Event('change', { bubbles: true }));
                        return true;
                    }"#,
                    vec![Value::String(value.to_owned())],
                )
                .await?;
            if matched.as_bool() != Some(true) {
                bail!("No option \"{value}\" found in select target \"{target}\".");
            }
            Ok(json!({ "selected": target, "value": value }))
        }
        "press" => {
            let key = step.key.as_deref().context("press step missing key")?;
            if let Some(target) = step.target.as_deref() {
                let object_id = wait_for_element(&context.page, target, true, timeout).await?;
                context
                    .page
                    .call_on_object_value(&object_id, "function() { this.focus(); }", vec![])
                    .await?;
            }
            context.page.dispatch_key(key).await?;
            Ok(json!({ "pressed": key }))
        }
        "wait" => {
            let target = step.target.as_deref().context("wait step missing target")?;
            let state = step.state.as_deref().unwrap_or("visible");
            match state {
                "visible" => {
                    wait_for_element(&context.page, target, true, timeout).await?;
                }
                "hidden" => {
                    wait_until_hidden(&context.page, target, timeout).await?;
                }
                other => bail!("Unsupported wait state \"{other}\" (expected visible or hidden)."),
            }
            Ok(json!({ "waited": target, "state": state }))
        }
        "expectText" => {
            let expected = step
                .text
                .as_deref()
                .context("expectText step missing text")?;
            let label = step.target.as_deref().unwrap_or("body");
            let deadline = Instant::now() + timeout;
            while Instant::now() < deadline {
                if let Some(text) = read_target_text(&context.page, step.target.as_deref()).await?
                    && text.contains(expected)
                {
                    return Ok(json!({ "matchedText": expected }));
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            bail!("Timed out waiting for text \"{expected}\" in {label}.");
        }
        "expectNoText" => {
            let absent = step
                .text
                .as_deref()
                .context("expectNoText step missing text")?;
            let label = step.target.as_deref().unwrap_or("body");
            let deadline = Instant::now() + timeout;
            while Instant::now() < deadline {
                let text = read_target_text(&context.page, step.target.as_deref())
                    .await?
                    .unwrap_or_default();
                if !text.contains(absent) {
                    return Ok(json!({ "absentText": absent }));
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            bail!("Timed out waiting for text \"{absent}\" to disappear from {label}.");
        }
        "expectUrl" => {
            let contains = step
                .contains
                .as_deref()
                .context("expectUrl step missing contains")?;
            let deadline = Instant::now() + timeout;
            while Instant::now() < deadline {
                let current = context.page.current_url().await?;
                if current.contains(contains) {
                    return Ok(json!({ "url": current }));
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            let current = context.page.current_url().await?;
            bail!("Timed out waiting for URL to include \"{contains}\". Current URL: {current}");
        }
        "aria" => {
            let file = step.file.as_deref().context("aria step missing file")?;
            let snapshot = capture_aria_snapshot(&context.page, step.target.as_deref()).await?;
            let output_path = resolve_artifact_path(&context.feature_directory, file)?;
            fs::write(&output_path, format!("{snapshot}\n"))?;
            let path_string = output_path.to_string_lossy().into_owned();
            context.artifacts.push(path_string.clone());
            Ok(json!({ "artifact": path_string }))
        }
        "screenshot" => {
            let file = step
                .file
                .as_deref()
                .context("screenshot step missing file")?;
            let png = context
                .page
                .capture_screenshot(step.full_page.unwrap_or(false))
                .await?;
            let output_path = resolve_artifact_path(&context.feature_directory, file)?;
            fs::write(&output_path, png)?;
            let path_string = output_path.to_string_lossy().into_owned();
            context.artifacts.push(path_string.clone());
            Ok(json!({ "artifact": path_string }))
        }
        unsupported => bail!("Unsupported step op \"{unsupported}\" at step {index}."),
    }
}

async fn capture_aria_snapshot(page: &CdpPage, target: Option<&str>) -> Result<String> {
    let root_backend_id = if let Some(target) = target {
        if let Some(object_id) = resolve_target(page, target).await? {
            page.describe_backend_node(&object_id).await?
        } else {
            bail!("Target \"{target}\" not found for aria snapshot.");
        }
    } else {
        None
    };
    let nodes = page.full_ax_tree().await?;
    Ok(format_aria_snapshot(&nodes, root_backend_id))
}

async fn capture_failure_artifacts(context: &mut DriveContext) -> Result<()> {
    let screenshot_path = resolve_artifact_path(&context.feature_directory, "failure.png")?;
    let aria_path = resolve_artifact_path(&context.feature_directory, "failure.aria.txt")?;
    if let Ok(png) = context.page.capture_screenshot(true).await {
        let _ = fs::write(&screenshot_path, png);
        context
            .artifacts
            .push(screenshot_path.to_string_lossy().into_owned());
    }
    if let Ok(snapshot) = capture_aria_snapshot(&context.page, None).await {
        let _ = fs::write(&aria_path, format!("{snapshot}\n"));
        context
            .artifacts
            .push(aria_path.to_string_lossy().into_owned());
    }
    Ok(())
}

async fn wait_for_element(
    page: &CdpPage,
    target: &str,
    require_visible: bool,
    timeout: Duration,
) -> Result<String> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(object_id) = resolve_target(page, target).await?
            && (!require_visible || is_visible(page, &object_id).await?)
        {
            return Ok(object_id);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    bail!("Timed out waiting for target \"{target}\" to become visible.")
}

async fn wait_until_hidden(page: &CdpPage, target: &str, timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        match resolve_target(page, target).await? {
            None => return Ok(()),
            Some(object_id) if !is_visible(page, &object_id).await? => return Ok(()),
            _ => {}
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    bail!("Timed out waiting for target \"{target}\" to become hidden.")
}

async fn is_visible(page: &CdpPage, object_id: &str) -> Result<bool> {
    let value = page
        .call_on_object_value(
            object_id,
            r#"function() {
                if (!this || !this.isConnected) return false;
                const dialog = this.closest('dialog');
                if (dialog && !dialog.open) return false;
                if (this.closest('[hidden]')) return false;
                const style = getComputedStyle(this);
                if (style.display === 'none' || style.visibility === 'hidden') return false;
                const rect = this.getBoundingClientRect();
                return rect.width > 0 || rect.height > 0 || this.getClientRects().length > 0;
            }"#,
            vec![],
        )
        .await?;
    Ok(value.as_bool().unwrap_or(false))
}

async fn scroll_and_center(page: &CdpPage, object_id: &str, target: &str) -> Result<(f64, f64)> {
    let value = page
        .call_on_object_value(
            object_id,
            r#"function() {
                this.scrollIntoView({ block: 'center', inline: 'center' });
                const rect = this.getBoundingClientRect();
                return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2, w: rect.width, h: rect.height };
            }"#,
            vec![],
        )
        .await?;
    let width = value.get("w").and_then(Value::as_f64).unwrap_or(0.0);
    let height = value.get("h").and_then(Value::as_f64).unwrap_or(0.0);
    if width <= 0.0 && height <= 0.0 {
        bail!("Target \"{target}\" has zero size and cannot be clicked.");
    }
    let x = value.get("x").and_then(Value::as_f64).unwrap_or(0.0);
    let y = value.get("y").and_then(Value::as_f64).unwrap_or(0.0);
    Ok((x, y))
}

async fn read_target_text(page: &CdpPage, target: Option<&str>) -> Result<Option<String>> {
    let Some(target) = target else {
        let value = page
            .eval_value("document.body ? document.body.textContent : ''")
            .await?;
        return Ok(Some(value.as_str().unwrap_or_default().to_owned()));
    };
    let Some(object_id) = resolve_target(page, target).await? else {
        return Ok(None);
    };
    let value = page
        .call_on_object_value(
            &object_id,
            "function() { return this.textContent || ''; }",
            vec![],
        )
        .await?;
    Ok(Some(value.as_str().unwrap_or_default().to_owned()))
}

async fn resolve_target(page: &CdpPage, target: &str) -> Result<Option<String>> {
    let mut scope: Option<String> = None;
    for segment in target.split(" >> ") {
        let trimmed = segment.trim();
        let next = resolve_segment(page, scope.as_deref(), trimmed).await?;
        let Some(object_id) = next else {
            return Ok(None);
        };
        scope = Some(object_id);
    }
    Ok(scope)
}

async fn resolve_segment(
    page: &CdpPage,
    scope: Option<&str>,
    segment: &str,
) -> Result<Option<String>> {
    if let Some(expr) = segment.strip_prefix("role=") {
        return resolve_role(page, scope, expr).await;
    }
    let scope_id = match scope {
        Some(id) => id.to_owned(),
        None => match page.eval_object("document").await? {
            Some(id) => id,
            None => return Ok(None),
        },
    };
    if let Some(label) = segment.strip_prefix("label=") {
        return page
            .call_on_object_remote(
                &scope_id,
                r#"function(needle) {
                    const lower = needle.toLowerCase();
                    const root = this.nodeType === 9 ? this : this;
                    for (const label of root.querySelectorAll('label')) {
                        const text = (label.textContent || '').trim().toLowerCase();
                        if (!text.includes(lower)) continue;
                        if (label.control) return label.control;
                        const forId = label.getAttribute('for');
                        if (forId) {
                            const target = document.getElementById(forId);
                            if (target) return target;
                        }
                        const nested = label.querySelector('input, textarea, select');
                        if (nested) return nested;
                    }
                    for (const el of root.querySelectorAll('[aria-label]')) {
                        if ((el.getAttribute('aria-label') || '').toLowerCase().includes(lower)) {
                            return el;
                        }
                    }
                    return null;
                }"#,
                vec![Value::String(label.to_owned())],
            )
            .await;
    }
    if let Some(placeholder) = segment.strip_prefix("placeholder=") {
        return page
            .call_on_object_remote(
                &scope_id,
                r#"function(needle) {
                    const lower = needle.toLowerCase();
                    for (const el of this.querySelectorAll('[placeholder]')) {
                        if ((el.getAttribute('placeholder') || '').toLowerCase().includes(lower)) {
                            return el;
                        }
                    }
                    return null;
                }"#,
                vec![Value::String(placeholder.to_owned())],
            )
            .await;
    }
    if let Some(text) = segment.strip_prefix("text=") {
        return page
            .call_on_object_remote(
                &scope_id,
                r#"function(needle) {
                    const lower = needle.toLowerCase();
                    const base = this.nodeType === 9 ? this.body : this;
                    if (!base) return null;
                    const candidates = [base, ...base.querySelectorAll('*')];
                    let best = null;
                    for (const el of candidates) {
                        if (['SCRIPT', 'STYLE', 'NOSCRIPT'].includes(el.tagName)) continue;
                        const content = (el.textContent || '').toLowerCase();
                        if (!content.includes(lower)) continue;
                        const childMatches = Array.from(el.children).some((child) =>
                            (child.textContent || '').toLowerCase().includes(lower)
                        );
                        if (!childMatches) {
                            best = el;
                            break;
                        }
                        if (!best) best = el;
                    }
                    return best;
                }"#,
                vec![Value::String(text.to_owned())],
            )
            .await;
    }
    let selector = segment.strip_prefix("css=").unwrap_or(segment);
    page.call_on_object_remote(
        &scope_id,
        "function(sel) { return this.querySelector(sel); }",
        vec![Value::String(selector.to_owned())],
    )
    .await
}

async fn resolve_role(
    page: &CdpPage,
    scope: Option<&str>,
    expression: &str,
) -> Result<Option<String>> {
    let query = parse_role_target(expression)?;
    let nodes = page.full_ax_tree().await?;
    let matches = find_role_backend_nodes(&nodes, &query);
    let mut fallback = None;
    for backend_id in matches {
        let Some(object_id) = page.resolve_backend_node(backend_id).await? else {
            continue;
        };
        if let Some(scope_id) = scope {
            let contained = element_in_scope(page, scope_id, &object_id).await?;
            if !contained {
                continue;
            }
        }
        if is_visible(page, &object_id).await? {
            return Ok(Some(object_id));
        }
        if fallback.is_none() {
            fallback = Some(object_id);
        }
    }
    Ok(fallback)
}

async fn element_in_scope(page: &CdpPage, scope_id: &str, candidate_id: &str) -> Result<bool> {
    let result = page
        .send(
            "Runtime.callFunctionOn",
            json!({
                "objectId": scope_id,
                "functionDeclaration": "function(child) { return this === child || this.contains(child); }",
                "arguments": [{ "objectId": candidate_id }],
                "returnByValue": true
            }),
        )
        .await?;
    Ok(result
        .get("result")
        .and_then(|obj| obj.get("value"))
        .and_then(Value::as_bool)
        .unwrap_or(false))
}

fn resolve_artifact_path(feature_directory: &Path, filename: &str) -> Result<PathBuf> {
    fs::create_dir_all(feature_directory)
        .with_context(|| format!("creating {}", feature_directory.display()))?;
    Ok(feature_directory.join(filename))
}

fn write_transcript(feature_directory: &Path, filename: &str, payload: &Value) -> Result<PathBuf> {
    let path = resolve_artifact_path(feature_directory, filename)?;
    let mut json = serde_json::to_string_pretty(payload)?;
    json.push('\n');
    fs::write(&path, json).with_context(|| format!("writing {}", path.display()))?;
    Ok(path)
}
