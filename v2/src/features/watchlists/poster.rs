//! Shared TMDB poster URL construction for browse covers and timeline rows.

/// Builds a browser poster URL from a stored path or absolute URL.
///
/// Empty paths stay empty. Absolute `http(s)` URLs pass through. Relative TMDB
/// paths are prefixed with `image_base` (including size, e.g. `w200/` or `w500/`).
pub(super) fn poster_url(path: &str, image_base: &str) -> String {
    if path.is_empty() {
        String::new()
    } else if path.starts_with("https://") || path.starts_with("http://") {
        path.into()
    } else {
        format!("{image_base}{}", path.trim_start_matches('/'))
    }
}
