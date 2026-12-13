pub(super) fn poster_url(path: &str, image_base: &str) -> String {
    if path.is_empty() {
        String::new()
    } else if path.starts_with("https://") || path.starts_with("http://") {
        path.into()
    } else {
        format!("{image_base}{}", path.trim_start_matches('/'))
    }
}
