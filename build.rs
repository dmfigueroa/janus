//! Embed static assets and derive their URL versions from their bytes at build time.

use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    env,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

fn main() {
    let static_dir = Path::new("static");
    let pwa_dir = Path::new("pwa");
    let templates_dir = Path::new("templates");
    let src_dir = Path::new("src");
    let askama_config = Path::new("askama.toml");
    println!("cargo:rerun-if-changed={}", static_dir.display());
    println!("cargo:rerun-if-changed={}", pwa_dir.display());
    println!("cargo:rerun-if-changed={}", templates_dir.display());
    println!("cargo:rerun-if-changed={}", src_dir.display());
    println!("cargo:rerun-if-changed={}", askama_config.display());

    let assets = embedded_assets(static_dir);
    let (pwa_code, pwa_ver) = render_pwa(&assets, pwa_dir);
    let render_ver = render_version(&pwa_ver, templates_dir, src_dir, askama_config);
    let output = PathBuf::from(env::var("OUT_DIR").expect("Cargo sets OUT_DIR"));
    write_if_changed(
        &output.join("static_assets.rs"),
        &render_manifest(&assets, &render_ver),
    );
    write_if_changed(&output.join("pwa_assets.rs"), &pwa_code);
}

fn write_if_changed(path: &Path, content: &str) {
    if fs::read(path).is_ok_and(|existing| existing == content.as_bytes()) {
        return;
    }
    fs::write(path, content).expect("generated asset file must be writable");
}

struct Asset {
    path: String,
    version: String,
    content_type: &'static str,
    source: PathBuf,
}

impl Asset {
    fn url(&self) -> String {
        format!("/static/{}?v={}", self.path, self.version)
    }
}

/// Static files with a known browser content type, keyed by their URL path.
fn embedded_assets(root: &Path) -> Vec<Asset> {
    let mut sources = BTreeMap::new();
    collect_sources(root, root, &mut sources);
    sources
        .into_iter()
        .filter_map(|(path, source)| {
            println!("cargo:rerun-if-changed={}", source.display());
            let content_type = content_type(&path)?;
            let bytes = fs::read(&source).expect("static asset must be readable");
            Some(Asset {
                version: sha256_hex(&bytes),
                path,
                content_type,
                source,
            })
        })
        .collect()
}

fn collect_sources(root: &Path, directory: &Path, sources: &mut BTreeMap<String, PathBuf>) {
    let entries = fs::read_dir(directory).expect("static asset directory must be readable");
    for entry in entries {
        let entry = entry.expect("static asset entry must be readable");
        let path = entry.path();
        if path.is_dir() {
            collect_sources(root, &path, sources);
        } else if path.is_file()
            && let Some(relative) = relative_path(root, &path)
        {
            let source = fs::canonicalize(&path).expect("static asset must resolve");
            sources.insert(relative, source);
        }
    }
}

fn relative_path(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    Some(
        relative
            .components()
            .map(|component| component.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
    )
}

/// Browser content type for an embedded asset, or `None` when it must stay private.
fn content_type(path: &str) -> Option<&'static str> {
    match Path::new(path).extension()?.to_str()? {
        "css" => Some("text/css"),
        "js" => Some("text/javascript"),
        "json" => Some("application/json"),
        "svg" => Some("image/svg+xml"),
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "ico" => Some("image/x-icon"),
        "woff2" => Some("font/woff2"),
        _ => None,
    }
}

fn render_manifest(assets: &[Asset], render_version: &str) -> String {
    let mut code = String::new();
    writeln!(
        code,
        "/// Build-time fingerprint of static assets, templates, and Rust sources.\npub const RENDER_VERSION: &str = {render_version:?};\n"
    )
    .expect("writing to a String cannot fail");
    code.push_str("pub static EMBEDDED_ASSETS: &[EmbeddedAsset] = &[\n");
    for asset in assets {
        let source = asset
            .source
            .to_str()
            .expect("static asset paths must be UTF-8");
        let etag = format!("\"{}\"", asset.version);
        writeln!(
            code,
            "    EmbeddedAsset {{ path: {:?}, version: {:?}, etag: {etag:?}, url: {:?}, content_type: {:?}, bytes: include_bytes!({source:?}) }},",
            asset.path,
            asset.version,
            asset.url(),
            asset.content_type,
        )
        .expect("writing to a String cannot fail");
    }
    code.push_str("];\n\n");

    let mut names = HashMap::new();
    for asset in assets {
        if asset.path.starts_with("icons/") {
            continue;
        }
        let name = constant_name(&asset.path);
        if let Some(previous) = names.insert(name.clone(), asset.path.clone()) {
            panic!(
                "static assets {previous:?} and {:?} share the generated constant {name}",
                asset.path
            );
        }
        writeln!(
            code,
            "/// Versioned URL for `{}`.\npub const {name}: &str = {:?};",
            asset.path,
            asset.url()
        )
        .expect("writing to a String cannot fail");
    }
    code
}

/// `app.css` becomes `APP_CSS_URL`, so templates can reference embedded assets.
fn constant_name(path: &str) -> String {
    let mut name = String::with_capacity(path.len() + 4);
    for character in path.chars() {
        name.push(if character.is_ascii_alphanumeric() {
            character.to_ascii_uppercase()
        } else {
            '_'
        });
    }
    name.push_str("_URL");
    name
}

/// Lowercase hexadecimal SHA-256 digest of `bytes`.
fn sha256_hex(bytes: &[u8]) -> String {
    let mut version = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(version, "{byte:02x}").expect("writing to a String cannot fail");
    }
    version
}

/// Generated PWA sources and the cache version derived from every browser asset.
fn render_pwa(assets: &[Asset], pwa_dir: &Path) -> (String, String) {
    let manifest_template = read_template(pwa_dir, "manifest.webmanifest");
    let worker_template = read_template(pwa_dir, "service-worker.js");
    let version = pwa_version(assets, &manifest_template, &worker_template);
    let precache_urls = assets
        .iter()
        .map(|asset| format!("  {:?},", asset.url()))
        .collect::<Vec<_>>()
        .join("\n");
    let manifest = manifest_template
        .replace("__ICON_192_URL__", &asset_url(assets, "icons/icon-192.png"))
        .replace("__ICON_512_URL__", &asset_url(assets, "icons/icon-512.png"));
    let worker = worker_template
        .replace("__PWA_VERSION__", &version)
        .replace("__PRECACHE_URLS__", &format!("[\n{precache_urls}\n]"));

    let mut code = String::new();
    writeln!(code, "pub const PWA_VERSION: &str = {version:?};")
        .expect("writing to a String cannot fail");
    push_generated_constant(&mut code, "MANIFEST_BODY", &manifest);
    push_generated_constant(&mut code, "SERVICE_WORKER_BODY", &worker);
    (code, version)
}

/// Deterministic fingerprint covering browser assets, Askama templates/config, and Rust sources.
/// Optional paths (`templates/`, `askama.toml`) may be absent during Dockerfile's stub dependency build.
fn render_version(
    pwa_version: &str,
    templates_dir: &Path,
    src_dir: &Path,
    askama_config: &Path,
) -> String {
    let mut hasher = Sha256::new();
    hash_chunk(&mut hasher, b"pwa", pwa_version.as_bytes());
    if askama_config.is_file() {
        let bytes = fs::read(askama_config).expect("askama.toml must be readable");
        hash_chunk(&mut hasher, b"askama.toml", &bytes);
    }
    for (prefix, directory) in [("templates", templates_dir), ("src", src_dir)] {
        if !directory.is_dir() {
            continue;
        }
        let mut sources = BTreeMap::new();
        collect_sources(directory, directory, &mut sources);
        for (relative, source) in sources {
            println!("cargo:rerun-if-changed={}", source.display());
            let bytes = fs::read(&source).expect("server render source must be readable");
            let key = format!("{prefix}/{relative}");
            hash_chunk(&mut hasher, key.as_bytes(), &bytes);
        }
    }
    let digest = hasher.finalize();
    let mut version = String::with_capacity(digest.len() * 2);
    for byte in digest {
        write!(version, "{byte:02x}").expect("writing to a String cannot fail");
    }
    version
}

fn hash_chunk(hasher: &mut Sha256, label: &[u8], bytes: &[u8]) {
    hasher.update((label.len() as u64).to_le_bytes());
    hasher.update(label);
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

fn read_template(directory: &Path, name: &str) -> String {
    let path = directory.join(name);
    println!("cargo:rerun-if-changed={}", path.display());
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("PWA template {name} must be readable: {error}"))
}

fn asset_url(assets: &[Asset], path: &str) -> String {
    assets
        .iter()
        .find(|asset| asset.path == path)
        .map(Asset::url)
        .unwrap_or_else(|| panic!("PWA asset {path} must be embedded"))
}

fn pwa_version(assets: &[Asset], manifest: &str, worker: &str) -> String {
    let mut hasher = Sha256::new();
    for asset in assets {
        hasher.update(asset.path.as_bytes());
        hasher.update([0]);
        hasher.update(asset.version.as_bytes());
        hasher.update(b"\n");
    }
    hasher.update(manifest.as_bytes());
    hasher.update(worker.as_bytes());
    let digest = hasher.finalize();
    let mut version = String::with_capacity(digest.len() * 2);
    for byte in digest {
        write!(version, "{byte:02x}").expect("writing to a String cannot fail");
    }
    version
}

fn push_generated_constant(code: &mut String, name: &str, content: &str) {
    let version = sha256_hex(content.as_bytes());
    let path = PathBuf::from(env::var("OUT_DIR").expect("Cargo sets OUT_DIR"))
        .join(format!("{}.{name}", version));
    write_if_changed(&path, content);
    writeln!(
        code,
        "pub const {name}: &str = include_str!({:?});\npub const {name}_ETAG: &str = {etag:?};",
        path.to_str().expect("generated paths must be UTF-8"),
        etag = format!("\"{version}\""),
    )
    .expect("writing to a String cannot fail");
}
