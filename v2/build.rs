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
    println!("cargo:rerun-if-changed={}", static_dir.display());
    println!("cargo:rerun-if-changed={}", pwa_dir.display());

    let output = PathBuf::from(env::var("OUT_DIR").expect("Cargo sets OUT_DIR"));
    let assets = embedded_assets(static_dir, &output);
    fs::write(output.join("static_assets.rs"), render_manifest(&assets))
        .expect("static asset manifest must be writable");
    fs::write(output.join("pwa_assets.rs"), render_pwa(&assets, pwa_dir))
        .expect("PWA manifest must be writable");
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
fn embedded_assets(root: &Path, output: &Path) -> Vec<Asset> {
    let mut sources = BTreeMap::new();
    collect_sources(root, root, &mut sources);
    sources
        .into_iter()
        .filter_map(|(path, source)| {
            let content_type = content_type(&path)?;
            let raw = fs::read(&source).expect("static asset must be readable");
            let (bytes, embedded_source) = if should_minify_css(&path) {
                let text =
                    String::from_utf8(raw).expect("first-party CSS static asset must be UTF-8");
                let minified = minify_css(&text).into_bytes();
                let minified_path = output.join("minified").join(&path);
                if let Some(parent) = minified_path.parent() {
                    fs::create_dir_all(parent).expect("minified CSS directory must be writable");
                }
                fs::write(&minified_path, &minified).expect("minified CSS must be writable");
                (minified, minified_path)
            } else {
                (raw, source)
            };
            Some(Asset {
                version: sha256_hex(&bytes),
                path,
                content_type,
                source: embedded_source,
            })
        })
        .collect()
}

fn should_minify_css(path: &str) -> bool {
    path.ends_with(".css") && !path.ends_with(".min.css")
}

/// Strips comments and redundant whitespace while keeping selector descendant
/// spaces before `:`, string literals, and `calc()` operator spacing intact.
fn minify_css(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = String::with_capacity(input.len());
    let mut index = 0;
    let mut quote: Option<u8> = None;
    let mut pending_space = false;
    let mut suppress_space = true;

    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(delimiter) = quote {
            let character = input[index..]
                .chars()
                .next()
                .expect("index is on a UTF-8 character boundary");
            output.push(character);
            index += character.len_utf8();
            if byte == b'\\' && index < bytes.len() {
                let escaped = input[index..]
                    .chars()
                    .next()
                    .expect("index is on a UTF-8 character boundary");
                output.push(escaped);
                index += escaped.len_utf8();
            } else if byte == delimiter {
                quote = None;
            }
            continue;
        }
        if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
            index += 2;
            while index + 1 < bytes.len() && !(bytes[index] == b'*' && bytes[index + 1] == b'/') {
                index += 1;
            }
            index = (index + 2).min(bytes.len());
            pending_space = true;
            continue;
        }
        if byte.is_ascii_whitespace() {
            pending_space = true;
            index += 1;
            continue;
        }
        match byte {
            b'"' | b'\'' => {
                if pending_space && !suppress_space {
                    output.push(' ');
                }
                quote = Some(byte);
                output.push(byte as char);
                pending_space = false;
                suppress_space = false;
                index += 1;
            }
            b'{' | b'}' | b';' | b',' => {
                if byte == b'}' && output.ends_with(';') {
                    output.pop();
                } else if byte == b';' && output.ends_with(':') {
                    output.push(' ');
                }
                output.push(byte as char);
                pending_space = false;
                suppress_space = true;
                index += 1;
            }
            b':' => {
                if pending_space && !suppress_space {
                    output.push(' ');
                }
                output.push(':');
                pending_space = false;
                suppress_space = true;
                index += 1;
            }
            _ => {
                if pending_space && !suppress_space {
                    output.push(' ');
                }
                let character = input[index..]
                    .chars()
                    .next()
                    .expect("index is on a UTF-8 character boundary");
                output.push(character);
                pending_space = false;
                suppress_space = false;
                index += character.len_utf8();
            }
        }
    }
    output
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

fn render_manifest(assets: &[Asset]) -> String {
    let mut code = String::new();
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
fn render_pwa(assets: &[Asset], pwa_dir: &Path) -> String {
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
    code
}

fn read_template(directory: &Path, name: &str) -> String {
    fs::read_to_string(directory.join(name))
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
    fs::write(&path, content).expect("generated PWA file must be writable");
    writeln!(
        code,
        "pub const {name}: &str = include_str!({:?});\npub const {name}_ETAG: &str = {etag:?};",
        path.to_str().expect("generated paths must be UTF-8"),
        etag = format!("\"{version}\""),
    )
    .expect("writing to a String cannot fail");
}
