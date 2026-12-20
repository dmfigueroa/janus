use anyhow::{Context, Result, bail};
use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use tar::Archive;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Oxlint,
    Oxfmt,
}

struct PinnedRelease {
    binary_name: &'static str,
    version: &'static str,
    tag_prefix: &'static str,
    triple: &'static str,
    sha256: &'static str,
}

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Self::Oxlint => "oxlint",
            Self::Oxfmt => "oxfmt",
        }
    }

    pub fn version(self) -> &'static str {
        match self {
            Self::Oxlint => "1.98.0",
            Self::Oxfmt => "0.83.0",
        }
    }

    fn release(self) -> Result<PinnedRelease> {
        let triple = host_triple()?;
        let sha256 = match (self, triple) {
            (Self::Oxlint, "x86_64-unknown-linux-gnu") => {
                "d2164b6549c2caf308ea755ca5aeab486fe7a0132e1bdc7f29d5f9423d1c559f"
            }
            (Self::Oxlint, "x86_64-unknown-linux-musl") => {
                "72eb71df0560331f1277b1158beabe2dc3b807001acd4d33d7f4c1c5bdea4c05"
            }
            (Self::Oxlint, "aarch64-unknown-linux-gnu") => {
                "4698e95af76f890d10b1f0df689eec041071329cfc71520e9d4fb358ff9f88fc"
            }
            (Self::Oxlint, "aarch64-unknown-linux-musl") => {
                "a7244cd7780cf00454a1c5e6760f3b11cf9f0b007e06398ff24402f1ba456dba"
            }
            (Self::Oxlint, "x86_64-apple-darwin") => {
                "43033b146465082790cefc6cd865242f4409e1b3bcd73fb72223fea3e91a7d4e"
            }
            (Self::Oxlint, "aarch64-apple-darwin") => {
                "4502b0981bdcb2baf3742da4a360dd27698e203b71efc40356967bbb5e9297e4"
            }
            (Self::Oxfmt, "x86_64-unknown-linux-gnu") => {
                "a5c76f580e4f57e4a853af57b6d4d8a217b1be25ad1736f5887fd64b62cd7df9"
            }
            (Self::Oxfmt, "x86_64-unknown-linux-musl") => {
                "fe59ef8624aa2337d07c05469e1d19143d42a4b014a19d8088ff846c086a875c"
            }
            (Self::Oxfmt, "aarch64-unknown-linux-gnu") => {
                "d5b0030d10f176c8cef7ebdab6a8c872f56e2290814cf19b05fa73a2b353ffb3"
            }
            (Self::Oxfmt, "aarch64-unknown-linux-musl") => {
                "2923e62a77b3d07ce23c4c5e7f41a8c2f5dcc6334eea2847040cebf7901dbcde"
            }
            (Self::Oxfmt, "x86_64-apple-darwin") => {
                "182849768980b02e9e544eb5dd263f465ea3cd87579345906eb3db2c7b83bb55"
            }
            (Self::Oxfmt, "aarch64-apple-darwin") => {
                "7586663017faa8b9183e867aeaf9641294131ecca81441b9fce422df06d9d03d"
            }
            _ => bail!("No pinned {} checksum for target {triple}", self.name()),
        };

        Ok(PinnedRelease {
            binary_name: self.name(),
            version: self.version(),
            tag_prefix: match self {
                Self::Oxlint => "oxlint_v",
                Self::Oxfmt => "oxfmt_v",
            },
            triple,
            sha256,
        })
    }
}

impl PinnedRelease {
    fn archive_url(&self) -> String {
        format!(
            "https://github.com/oxc-project/oxc/releases/download/{prefix}{version}/{name}-{triple}.tar.gz",
            prefix = self.tag_prefix,
            version = self.version,
            name = self.binary_name,
            triple = self.triple,
        )
    }

    fn cache_path(&self) -> PathBuf {
        cache_root()
            .join(format!(
                "{}-{}-{}",
                self.binary_name, self.version, self.triple
            ))
            .join(self.binary_name)
    }
}

pub fn cache_root() -> PathBuf {
    if let Ok(explicit) = env::var("JANUS_XTASK_CACHE_DIR")
        && !explicit.trim().is_empty()
    {
        return PathBuf::from(explicit);
    }
    if let Ok(xdg) = env::var("XDG_CACHE_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg).join("janus-xtask/tools");
    }
    if let Some(home) = env::var_os("HOME") {
        return PathBuf::from(home).join(".cache/janus-xtask/tools");
    }
    env::temp_dir().join("janus-xtask/tools")
}

pub async fn ensure_tool(tool: Tool) -> Result<PathBuf> {
    let release = tool.release()?;
    let cached = release.cache_path();
    if cached.is_file() {
        return Ok(cached);
    }
    if let Some(preinstalled) = matching_system_binary(tool) {
        return Ok(preinstalled);
    }
    download_and_extract(&release, &cached).await?;
    Ok(cached)
}

pub async fn run_tool(tool: Tool, args: &[&str], working_directory: &Path) -> Result<()> {
    let binary = ensure_tool(tool).await?;
    let status = Command::new(&binary)
        .args(args)
        .current_dir(working_directory)
        .status()
        .with_context(|| format!("running {}", binary.display()))?;
    if !status.success() {
        bail!("{} failed with status {status}", tool.name());
    }
    Ok(())
}

fn matching_system_binary(tool: Tool) -> Option<PathBuf> {
    let output = Command::new(tool.name())
        .arg("--version")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let version_text = String::from_utf8_lossy(&output.stdout);
    if version_text.contains(tool.version()) {
        Some(PathBuf::from(tool.name()))
    } else {
        None
    }
}

async fn download_and_extract(release: &PinnedRelease, destination: &Path) -> Result<()> {
    let url = release.archive_url();
    eprintln!(
        "Downloading pinned {} {} ({})...",
        release.binary_name, release.version, release.triple
    );
    let bytes = reqwest::Client::new()
        .get(&url)
        .send()
        .await
        .with_context(|| format!("downloading {url}"))?
        .error_for_status()
        .with_context(|| format!("download returned error status for {url}"))?
        .bytes()
        .await
        .with_context(|| format!("reading response body for {url}"))?;

    verify_sha256(&bytes, release.sha256, &url)?;
    let binary_bytes = extract_binary_from_tar_gz(&bytes, release.binary_name, release.triple)?;
    write_executable_atomically(destination, &binary_bytes)
}

pub fn verify_sha256(bytes: &[u8], expected_hex: &str, label: &str) -> Result<()> {
    let digest = Sha256::digest(bytes);
    let actual_hex = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if actual_hex != expected_hex {
        bail!("SHA-256 mismatch for {label}: expected {expected_hex}, got {actual_hex}");
    }
    Ok(())
}

fn extract_binary_from_tar_gz(
    archive_bytes: &[u8],
    binary_name: &str,
    triple: &str,
) -> Result<Vec<u8>> {
    let expected_entry = format!("{binary_name}-{triple}");
    let decoder = GzDecoder::new(Cursor::new(archive_bytes));
    let mut archive = Archive::new(decoder);
    for entry in archive.entries().context("reading tar.gz entries")? {
        let mut entry = entry.context("reading tar.gz entry")?;
        let path = entry.path().context("reading entry path")?;
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        if file_name == expected_entry || file_name == binary_name {
            let mut contents = Vec::new();
            entry
                .read_to_end(&mut contents)
                .context("extracting binary from archive")?;
            return Ok(contents);
        }
    }
    bail!("Archive did not contain {expected_entry} or {binary_name}")
}

fn write_executable_atomically(destination: &Path, contents: &[u8]) -> Result<()> {
    let parent = destination
        .parent()
        .context("tool cache path has no parent directory")?;
    fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    let temporary = parent.join(format!(
        ".{}.tmp-{}",
        std::process::id(),
        Tool::Oxlint.version()
    ));
    fs::write(&temporary, contents).with_context(|| format!("writing {}", temporary.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o755))
            .with_context(|| format!("chmod {}", temporary.display()))?;
    }
    fs::rename(&temporary, destination).with_context(|| {
        format!(
            "moving {} to {}",
            temporary.display(),
            destination.display()
        )
    })?;
    Ok(())
}

fn host_triple() -> Result<&'static str> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64", not(target_env = "musl")))]
    {
        Ok("x86_64-unknown-linux-gnu")
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "musl"))]
    {
        Ok("x86_64-unknown-linux-musl")
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64", not(target_env = "musl")))]
    {
        Ok("aarch64-unknown-linux-gnu")
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64", target_env = "musl"))]
    {
        Ok("aarch64-unknown-linux-musl")
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        Ok("x86_64-apple-darwin")
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        Ok("aarch64-apple-darwin")
    }
    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
    )))]
    {
        bail!("Unsupported host platform for pinned oxc tools")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_sha256_accepts_matching_digest_and_rejects_tampered_bytes() {
        let expected = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        assert!(verify_sha256(b"hello", expected, "sample").is_ok());
        let error = verify_sha256(b"tampered", expected, "sample").unwrap_err();
        assert!(error.to_string().contains("SHA-256 mismatch"));
    }

    #[test]
    fn pinned_releases_exist_for_current_host() {
        assert!(Tool::Oxlint.release().is_ok());
        assert!(Tool::Oxfmt.release().is_ok());
    }
}
