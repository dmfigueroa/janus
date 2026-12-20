use anyhow::{Context, Result, bail};
use std::{
    fs::{self, OpenOptions},
    future::Future,
    net::TcpListener,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub fn reserve_free_port() -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0").context("reserving ephemeral TCP port")?;
    Ok(listener.local_addr()?.port())
}

pub fn spawn_detached(
    binary: &Path,
    args: &[&str],
    working_directory: &Path,
    env_vars: &[(&str, &str)],
    log_path: &Path,
) -> Result<u32> {
    let log_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .with_context(|| format!("opening log file {}", log_path.display()))?;
    let stderr_file = log_file
        .try_clone()
        .context("cloning log descriptor for stderr")?;

    let mut command = Command::new(binary);
    command
        .args(args)
        .current_dir(working_directory)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_file))
        .stderr(Stdio::from(stderr_file));
    for (key, value) in env_vars {
        command.env(key, value);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let child = command
        .spawn()
        .with_context(|| format!("spawning {}", binary.display()))?;
    Ok(child.id())
}

pub fn is_process_alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

pub fn read_command_line(pid: u32) -> String {
    let proc_path = format!("/proc/{pid}/cmdline");
    fs::read(&proc_path)
        .map(|bytes| {
            String::from_utf8_lossy(&bytes)
                .replace('\0', " ")
                .trim()
                .to_owned()
        })
        .unwrap_or_default()
}

pub fn matches_process_owner(pid: u32, expected_token: &str) -> bool {
    let cmdline = read_command_line(pid);
    cmdline.is_empty() || cmdline.contains(expected_token)
}

fn send_signal(pid: u32, signal: &str) {
    let group_target = format!("-{pid}");
    let signaled_group = Command::new("kill")
        .args([signal, "--", &group_target])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !signaled_group {
        let _ = Command::new("kill")
            .args([signal, &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

pub async fn stop_recorded_pid(pid: Option<u32>) -> bool {
    let Some(pid) = pid else {
        return false;
    };
    if !is_process_alive(pid) {
        return false;
    }
    send_signal(pid, "-TERM");
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if !is_process_alive(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    send_signal(pid, "-KILL");
    true
}

pub fn read_log_tail(log_path: &Path) -> String {
    let Ok(text) = fs::read_to_string(log_path) else {
        return String::new();
    };
    if text.len() <= 2000 {
        return text;
    }
    let start = text
        .char_indices()
        .rev()
        .find(|(index, _)| text.len() - *index >= 2000)
        .map(|(index, _)| index)
        .unwrap_or(0);
    text[start..].to_owned()
}

pub async fn wait_for_ready<F, Fut>(
    name: &str,
    pid: u32,
    log_path: &Path,
    mut check: F,
    timeout: Duration,
) -> Result<()>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if check().await {
            return Ok(());
        }
        if !is_process_alive(pid) {
            bail!(
                "{name} (pid {pid}) exited before becoming ready.\n{}",
                read_log_tail(log_path)
            );
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    bail!(
        "Timed out waiting for {name} to become ready. See {}.",
        log_path.display()
    );
}
