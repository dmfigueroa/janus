use crate::verify::aria::AxNode;
use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, Command},
    sync::{Mutex, mpsc, oneshot},
};
use tokio_tungstenite::tungstenite::Message;

type PendingRequests = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value>>>>>;

struct NetworkState {
    in_flight: HashSet<String>,
    last_activity: Instant,
    load_events: u64,
}

pub struct CdpPage {
    child: Child,
    profile_dir: PathBuf,
    next_id: AtomicU64,
    tx: mpsc::UnboundedSender<String>,
    pending: PendingRequests,
    network: Arc<Mutex<NetworkState>>,
}

impl Drop for CdpPage {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
        let _ = std::fs::remove_dir_all(&self.profile_dir);
    }
}

impl CdpPage {
    pub async fn launch(chromium_path: &Path, width: u32, height: u32) -> Result<Self> {
        let profile_dir = std::env::temp_dir().join(format!(
            "janus-cdp-profile-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        std::fs::create_dir_all(&profile_dir)
            .with_context(|| format!("creating {}", profile_dir.display()))?;

        let mut child = Command::new(chromium_path)
            .args([
                "--headless=new",
                "--remote-debugging-port=0",
                "--no-sandbox",
                "--disable-dev-shm-usage",
                "--disable-gpu",
                "--no-first-run",
                "--no-default-browser-check",
                &format!("--user-data-dir={}", profile_dir.display()),
                &format!("--window-size={width},{height}"),
                "about:blank",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("spawning Chromium at {}", chromium_path.display()))?;

        let stderr = child
            .stderr
            .take()
            .context("Chromium stderr was not captured")?;
        let browser_ws = read_devtools_ws_url(stderr).await?;
        let page_ws = resolve_page_ws_url(&browser_ws).await?;

        let (ws_stream, _) = tokio_tungstenite::connect_async(&page_ws)
            .await
            .with_context(|| format!("connecting to CDP target {page_ws}"))?;
        let (mut ws_sink, mut ws_source) = ws_stream.split();

        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        let pending: PendingRequests = Arc::new(Mutex::new(HashMap::new()));
        let network = Arc::new(Mutex::new(NetworkState {
            in_flight: HashSet::new(),
            last_activity: Instant::now(),
            load_events: 0,
        }));

        tokio::spawn(async move {
            while let Some(payload) = rx.recv().await {
                if ws_sink.send(Message::Text(payload.into())).await.is_err() {
                    break;
                }
            }
        });

        let pending_reader = Arc::clone(&pending);
        let network_reader = Arc::clone(&network);
        tokio::spawn(async move {
            while let Some(Ok(message)) = ws_source.next().await {
                if let Message::Text(text) = message
                    && let Ok(value) = serde_json::from_str::<Value>(text.as_str())
                {
                    handle_cdp_message(value, &pending_reader, &network_reader).await;
                }
            }
        });

        let page = Self {
            child,
            profile_dir,
            next_id: AtomicU64::new(1),
            tx,
            pending,
            network,
        };
        page.send("Page.enable", json!({})).await?;
        page.send("Runtime.enable", json!({})).await?;
        page.send("DOM.enable", json!({})).await?;
        page.send("Network.enable", json!({})).await?;
        page.send("Accessibility.enable", json!({})).await?;
        page.set_viewport(width, height).await?;
        Ok(page)
    }

    pub async fn send(&self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (reply_tx, reply_rx) = oneshot::channel();
        self.pending.lock().await.insert(id, reply_tx);
        let request = json!({ "id": id, "method": method, "params": params }).to_string();
        self.tx
            .send(request)
            .map_err(|_| anyhow!("CDP connection closed before sending {method}"))?;
        tokio::time::timeout(Duration::from_secs(30), reply_rx)
            .await
            .with_context(|| format!("CDP command {method} timed out"))?
            .map_err(|_| anyhow!("CDP response channel dropped for {method}"))?
    }

    pub async fn set_viewport(&self, width: u32, height: u32) -> Result<()> {
        self.send(
            "Emulation.setDeviceMetricsOverride",
            json!({
                "width": width,
                "height": height,
                "deviceScaleFactor": 1,
                "mobile": false
            }),
        )
        .await?;
        Ok(())
    }

    pub async fn navigate_and_wait_idle(&self, url: &str) -> Result<String> {
        let before_loads = {
            let mut state = self.network.lock().await;
            state.in_flight.clear();
            state.last_activity = Instant::now();
            state.load_events
        };

        let response = self.send("Page.navigate", json!({ "url": url })).await?;
        if let Some(error_text) = response.get("errorText").and_then(Value::as_str) {
            bail!("Navigation to {url} failed: {error_text}");
        }

        let load_deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < load_deadline {
            let loads = self.network.lock().await.load_events;
            if loads > before_loads {
                break;
            }
            let ready = self
                .eval_value("document.readyState")
                .await
                .ok()
                .and_then(|value| value.as_str().map(ToOwned::to_owned));
            if ready.as_deref() == Some("complete") && self.current_url().await? == url {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        let idle_deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < idle_deadline {
            let (in_flight, elapsed) = {
                let state = self.network.lock().await;
                (state.in_flight.len(), state.last_activity.elapsed())
            };
            if in_flight == 0 && elapsed >= Duration::from_millis(350) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        self.current_url().await
    }

    pub async fn current_url(&self) -> Result<String> {
        let value = self.eval_value("window.location.href").await?;
        Ok(value.as_str().unwrap_or_default().to_owned())
    }

    pub async fn eval_value(&self, expression: &str) -> Result<Value> {
        let result = self
            .send(
                "Runtime.evaluate",
                json!({
                    "expression": expression,
                    "returnByValue": true,
                    "awaitPromise": true
                }),
            )
            .await?;
        check_runtime_exception(&result)?;
        Ok(result
            .get("result")
            .and_then(|obj| obj.get("value"))
            .cloned()
            .unwrap_or(Value::Null))
    }

    pub async fn eval_object(&self, expression: &str) -> Result<Option<String>> {
        let result = self
            .send(
                "Runtime.evaluate",
                json!({
                    "expression": expression,
                    "returnByValue": false,
                    "awaitPromise": true
                }),
            )
            .await?;
        check_runtime_exception(&result)?;
        Ok(result
            .get("result")
            .and_then(|obj| obj.get("objectId"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned))
    }

    pub async fn call_on_object_value(
        &self,
        object_id: &str,
        function_declaration: &str,
        arguments: Vec<Value>,
    ) -> Result<Value> {
        let cdp_args: Vec<Value> = arguments
            .into_iter()
            .map(|value| json!({ "value": value }))
            .collect();
        let result = self
            .send(
                "Runtime.callFunctionOn",
                json!({
                    "objectId": object_id,
                    "functionDeclaration": function_declaration,
                    "arguments": cdp_args,
                    "returnByValue": true,
                    "awaitPromise": true
                }),
            )
            .await?;
        check_runtime_exception(&result)?;
        Ok(result
            .get("result")
            .and_then(|obj| obj.get("value"))
            .cloned()
            .unwrap_or(Value::Null))
    }

    pub async fn call_on_object_remote(
        &self,
        object_id: &str,
        function_declaration: &str,
        arguments: Vec<Value>,
    ) -> Result<Option<String>> {
        let cdp_args: Vec<Value> = arguments
            .into_iter()
            .map(|value| json!({ "value": value }))
            .collect();
        let result = self
            .send(
                "Runtime.callFunctionOn",
                json!({
                    "objectId": object_id,
                    "functionDeclaration": function_declaration,
                    "arguments": cdp_args,
                    "returnByValue": false,
                    "awaitPromise": true
                }),
            )
            .await?;
        check_runtime_exception(&result)?;
        Ok(result
            .get("result")
            .and_then(|obj| obj.get("objectId"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned))
    }

    pub async fn full_ax_tree(&self) -> Result<Vec<AxNode>> {
        let response = self.send("Accessibility.getFullAXTree", json!({})).await?;
        let nodes = response
            .get("nodes")
            .cloned()
            .unwrap_or(Value::Array(Vec::new()));
        serde_json::from_value(nodes).context("parsing Accessibility.getFullAXTree nodes")
    }

    pub async fn resolve_backend_node(&self, backend_node_id: i64) -> Result<Option<String>> {
        let response = self
            .send(
                "DOM.resolveNode",
                json!({ "backendNodeId": backend_node_id }),
            )
            .await?;
        Ok(response
            .get("object")
            .and_then(|obj| obj.get("objectId"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned))
    }

    pub async fn describe_backend_node(&self, object_id: &str) -> Result<Option<i64>> {
        let response = self
            .send("DOM.describeNode", json!({ "objectId": object_id }))
            .await?;
        Ok(response
            .get("node")
            .and_then(|node| node.get("backendNodeId"))
            .and_then(Value::as_i64))
    }

    pub async fn dispatch_click(&self, x: f64, y: f64) -> Result<()> {
        self.send(
            "Input.dispatchMouseEvent",
            json!({ "type": "mouseMoved", "x": x, "y": y }),
        )
        .await?;
        self.send(
            "Input.dispatchMouseEvent",
            json!({
                "type": "mousePressed",
                "x": x,
                "y": y,
                "button": "left",
                "clickCount": 1
            }),
        )
        .await?;
        self.send(
            "Input.dispatchMouseEvent",
            json!({
                "type": "mouseReleased",
                "x": x,
                "y": y,
                "button": "left",
                "clickCount": 1
            }),
        )
        .await?;
        Ok(())
    }

    pub async fn dispatch_key(&self, chord: &str) -> Result<()> {
        let spec = parse_key_chord(chord);
        let mut down_params = json!({
            "type": if spec.text.is_some() { "keyDown" } else { "rawKeyDown" },
            "modifiers": spec.modifiers,
            "key": spec.key,
            "code": spec.code,
            "windowsVirtualKeyCode": spec.key_code,
            "nativeVirtualKeyCode": spec.key_code,
        });
        if let Some(text) = &spec.text {
            down_params["text"] = Value::String(text.clone());
            down_params["unmodifiedText"] = Value::String(text.clone());
        }
        self.send("Input.dispatchKeyEvent", down_params).await?;
        self.send(
            "Input.dispatchKeyEvent",
            json!({
                "type": "keyUp",
                "modifiers": spec.modifiers,
                "key": spec.key,
                "code": spec.code,
                "windowsVirtualKeyCode": spec.key_code,
                "nativeVirtualKeyCode": spec.key_code,
            }),
        )
        .await?;
        Ok(())
    }

    pub async fn capture_screenshot(&self, full_page: bool) -> Result<Vec<u8>> {
        let params = if full_page {
            json!({ "format": "png", "captureBeyondViewport": true })
        } else {
            json!({ "format": "png" })
        };
        let response = self.send("Page.captureScreenshot", params).await?;
        let data = response
            .get("data")
            .and_then(Value::as_str)
            .context("CDP screenshot missing base64 data")?;
        BASE64.decode(data).context("decoding PNG screenshot")
    }
}

async fn read_devtools_ws_url(stderr: tokio::process::ChildStderr) -> Result<String> {
    let mut lines = BufReader::new(stderr).lines();
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut captured = Vec::new();
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(remaining, lines.next_line()).await {
            Ok(Ok(Some(line))) => {
                if let Some(ws) = line.split("DevTools listening on ").nth(1) {
                    return Ok(ws.trim().to_owned());
                }
                captured.push(line);
            }
            Ok(Ok(None)) => break,
            Ok(Err(error)) => bail!("reading Chromium stderr: {error}"),
            Err(_) => break,
        }
    }
    bail!(
        "Timed out waiting for Chromium DevTools endpoint. Stderr:\n{}",
        captured.join("\n")
    )
}

async fn resolve_page_ws_url(browser_ws: &str) -> Result<String> {
    let parsed = url::Url::parse(browser_ws).context("parsing browser DevTools URL")?;
    let host = parsed.host_str().unwrap_or("127.0.0.1");
    let port = parsed.port().context("browser DevTools URL missing port")?;
    let list_url = format!("http://{host}:{port}/json/list");
    let http = reqwest::Client::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Ok(response) = http.get(&list_url).send().await
            && let Ok(targets) = response.json::<Vec<Value>>().await
        {
            for target in targets {
                if target.get("type").and_then(Value::as_str) == Some("page")
                    && let Some(ws) = target.get("webSocketDebuggerUrl").and_then(Value::as_str)
                {
                    return Ok(ws.to_owned());
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    bail!("No CDP page target found at {list_url}")
}

async fn handle_cdp_message(
    message: Value,
    pending: &PendingRequests,
    network: &Arc<Mutex<NetworkState>>,
) {
    if let Some(id) = message.get("id").and_then(Value::as_u64) {
        if let Some(sender) = pending.lock().await.remove(&id) {
            let outcome = if let Some(error) = message.get("error") {
                Err(anyhow!("CDP error: {error}"))
            } else {
                Ok(message.get("result").cloned().unwrap_or(Value::Null))
            };
            let _ = sender.send(outcome);
        }
        return;
    }

    let Some(method) = message.get("method").and_then(Value::as_str) else {
        return;
    };
    let params = message.get("params");
    match method {
        "Page.loadEventFired" => {
            let mut state = network.lock().await;
            state.load_events += 1;
            state.last_activity = Instant::now();
        }
        "Network.requestWillBeSent" => {
            let resource_type = params
                .and_then(|p| p.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let request_url = params
                .and_then(|p| p.get("request"))
                .and_then(|r| r.get("url"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if resource_type != "EventSource"
                && !request_url.ends_with("/sync")
                && !request_url.contains("/sync?")
                && let Some(request_id) = params
                    .and_then(|p| p.get("requestId"))
                    .and_then(Value::as_str)
            {
                let mut state = network.lock().await;
                state.in_flight.insert(request_id.to_owned());
                state.last_activity = Instant::now();
            }
        }
        "Network.loadingFinished" | "Network.loadingFailed" => {
            if let Some(request_id) = params
                .and_then(|p| p.get("requestId"))
                .and_then(Value::as_str)
            {
                let mut state = network.lock().await;
                state.in_flight.remove(request_id);
                state.last_activity = Instant::now();
            }
        }
        _ => {}
    }
}

fn check_runtime_exception(result: &Value) -> Result<()> {
    if let Some(exception) = result.get("exceptionDetails") {
        let text = exception
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("JavaScript runtime error");
        bail!("{text}: {exception}");
    }
    Ok(())
}

struct KeySpec {
    modifiers: u32,
    key: String,
    code: String,
    key_code: u32,
    text: Option<String>,
}

fn parse_key_chord(chord: &str) -> KeySpec {
    let mut modifiers = 0u32;
    let parts: Vec<&str> = chord.split('+').collect();
    let base = parts.last().copied().unwrap_or(chord);
    for modifier in &parts[..parts.len().saturating_sub(1)] {
        match modifier.to_ascii_lowercase().as_str() {
            "alt" => modifiers |= 1,
            "control" | "ctrl" => modifiers |= 2,
            "meta" | "cmd" | "command" => modifiers |= 4,
            "shift" => modifiers |= 8,
            _ => {}
        }
    }
    let (key, code, key_code, text) = match base {
        "Enter" => ("Enter", "Enter", 13, Some("\r".to_owned())),
        "Escape" => ("Escape", "Escape", 27, None),
        "Tab" => ("Tab", "Tab", 9, None),
        "Space" | " " => (" ", "Space", 32, Some(" ".to_owned())),
        "Backspace" => ("Backspace", "Backspace", 8, None),
        "Delete" => ("Delete", "Delete", 46, None),
        "ArrowLeft" => ("ArrowLeft", "ArrowLeft", 37, None),
        "ArrowUp" => ("ArrowUp", "ArrowUp", 38, None),
        "ArrowRight" => ("ArrowRight", "ArrowRight", 39, None),
        "ArrowDown" => ("ArrowDown", "ArrowDown", 40, None),
        "Home" => ("Home", "Home", 36, None),
        "End" => ("End", "End", 35, None),
        "PageUp" => ("PageUp", "PageUp", 33, None),
        "PageDown" => ("PageDown", "PageDown", 34, None),
        other => {
            let first = other.chars().next().unwrap_or('\0');
            let key_code = first.to_ascii_uppercase() as u32;
            let text = (modifiers == 0 || modifiers == 8).then(|| other.to_owned());
            return KeySpec {
                modifiers,
                key: other.to_owned(),
                code: if first.is_ascii_alphabetic() {
                    format!("Key{}", first.to_ascii_uppercase())
                } else {
                    other.to_owned()
                },
                key_code,
                text,
            };
        }
    };
    KeySpec {
        modifiers,
        key: key.to_owned(),
        code: code.to_owned(),
        key_code,
        text,
    }
}
