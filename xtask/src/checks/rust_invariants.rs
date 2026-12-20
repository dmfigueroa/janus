//! Repository-level Rust invariants that span SQL, SeaORM queries, Compose forwarding, and test layout.
//!
//! Dylint evaluation: none of these checks require rustc type resolution (`rustc_private` + nightly
//! toolchain). `watchlists::Entity` is crate-private (`mod database`), raw SQL and
//! `ApiKey::Environment("...")` are literal checks, and test-binary layout is a filesystem check.
//! Keeping them in `xtask` preserves the single stable `rust-toolchain.toml` (1.94.0) workflow.

use crate::repo::{collect_files, read_text, relative_posix};
use anyhow::{Context, Result};
use regex::Regex;
use std::{collections::BTreeSet, fs, path::Path, sync::OnceLock};

const WATCHLIST_STORAGE_PATH: &str = "features/watchlists/storage.rs";

fn raw_watchlist_update_regex() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN
        .get_or_init(|| Regex::new(r"(?i)\bUPDATE\s+watchlists\s+SET\b").expect("valid sql regex"))
}

fn direct_orm_watchlist_update_regex() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(
            r"(?s)\bwatchlists::Entity::update(?:_many)?\b|\bQuery::update\(\).{0,120}?\.table\(\s*watchlists::Entity\s*\)",
        )
        .expect("valid orm regex")
    })
}

fn provider_key_regex() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r#"ApiKey::Environment\(\s*"([A-Z0-9_]+)"\s*\)"#).expect("valid provider regex")
    })
}

pub fn check_watchlist_updates(relative_path: &str, source: &str) -> Vec<String> {
    if relative_path == WATCHLIST_STORAGE_PATH {
        return Vec::new();
    }
    if !raw_watchlist_update_regex().is_match(source)
        && !direct_orm_watchlist_update_regex().is_match(source)
    {
        return Vec::new();
    }
    vec![format!(
        "src/{relative_path}: Route watchlist UPDATE writes through features::watchlists::storage::update_watchlists (or stamp_last_added) so updated_at = CURRENT_TIMESTAMP is never omitted."
    )]
}

pub fn extract_provider_env_keys(integration_sources: &[&str]) -> Vec<String> {
    let mut keys = Vec::new();
    let mut seen = BTreeSet::new();
    for source in integration_sources {
        for captures in provider_key_regex().captures_iter(source) {
            if let Some(key) = captures.get(1) {
                let value = key.as_str().to_owned();
                if seen.insert(value.clone()) {
                    keys.push(value);
                }
            }
        }
    }
    keys
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ComposeSection {
    None,
    V2,
    Environment,
}

fn next_compose_section(section: ComposeSection, line: &str) -> ComposeSection {
    if line.trim_end() == "  v2:" {
        return ComposeSection::V2;
    }
    if line.starts_with(|character: char| !character.is_whitespace())
        || (line.starts_with("  ")
            && line
                .as_bytes()
                .get(2)
                .is_some_and(|byte| !byte.is_ascii_whitespace()))
    {
        return ComposeSection::None;
    }
    if section == ComposeSection::V2 && line.trim_end() == "    environment:" {
        return ComposeSection::Environment;
    }
    if section == ComposeSection::Environment
        && line.starts_with("    ")
        && line
            .as_bytes()
            .get(4)
            .is_some_and(|byte| !byte.is_ascii_whitespace())
    {
        return ComposeSection::V2;
    }
    section
}

fn v2_environment_keys(compose_source: &str) -> BTreeSet<String> {
    static KEY_PATTERN: OnceLock<Regex> = OnceLock::new();
    let key_regex =
        KEY_PATTERN.get_or_init(|| Regex::new(r"^      ([A-Z0-9_]+):").expect("valid key regex"));
    let mut section = ComposeSection::None;
    let mut keys = BTreeSet::new();
    for line in compose_source.lines() {
        section = next_compose_section(section, line);
        if section == ComposeSection::Environment
            && let Some(captures) = key_regex.captures(line)
            && let Some(key) = captures.get(1)
        {
            keys.insert(key.as_str().to_owned());
        }
    }
    keys
}

pub fn check_compose_provider_keys(provider_keys: &[String], compose_source: &str) -> Vec<String> {
    let present = v2_environment_keys(compose_source);
    provider_keys
        .iter()
        .filter(|key| !present.contains(key.as_str()))
        .map(|key| {
            format!(
                "deploy/compose.yaml: Provider key {key} read via ApiKey::Environment(\"{key}\") in src/integrations/ must be forwarded under services.v2.environment (for example `{key}: ${{{key}:-}}`)."
            )
        })
        .collect()
}

pub fn check_integration_test_layout(test_root_entries: &[String]) -> Vec<String> {
    let mut top_level_rust: Vec<&str> = test_root_entries
        .iter()
        .map(String::as_str)
        .filter(|name| name.ends_with(".rs"))
        .collect();
    top_level_rust.sort_unstable();
    top_level_rust
        .into_iter()
        .map(|name| {
            format!(
                "tests/{name}: Top-level Rust integration test files compile a separate binary each. Move it under tests/integration/ and declare it in tests/integration/main.rs."
            )
        })
        .collect()
}

pub fn check_repo(repo_root: &Path) -> Result<Vec<String>> {
    let source_directory = repo_root.join("src");
    let tests_directory = repo_root.join("tests");
    let compose_path = repo_root.join("deploy/compose.yaml");

    let rust_files = collect_files(&source_directory, |path| {
        path.extension().is_some_and(|extension| extension == "rs")
    })?;
    let mut entries = Vec::with_capacity(rust_files.len());
    for file_path in rust_files {
        entries.push((
            relative_posix(&source_directory, &file_path),
            read_text(&file_path)?,
        ));
    }

    let mut violations = Vec::new();
    for (relative_path, source) in &entries {
        violations.extend(check_watchlist_updates(relative_path, source));
    }

    let integration_sources: Vec<&str> = entries
        .iter()
        .filter(|(relative_path, _)| relative_path.starts_with("integrations/"))
        .map(|(_, source)| source.as_str())
        .collect();
    let compose_source = read_text(&compose_path)?;
    let provider_keys = extract_provider_env_keys(&integration_sources);
    violations.extend(check_compose_provider_keys(&provider_keys, &compose_source));

    let mut test_root_entries = Vec::new();
    for entry in fs::read_dir(&tests_directory)
        .with_context(|| format!("reading {}", tests_directory.display()))?
    {
        let entry =
            entry.with_context(|| format!("reading entry in {}", tests_directory.display()))?;
        test_root_entries.push(entry.file_name().to_string_lossy().into_owned());
    }
    violations.extend(check_integration_test_layout(&test_root_entries));

    Ok(violations)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_raw_update_watchlists_sql_from_pr_403_and_pr_420() {
        let addition_mistake = r#"
            transaction.execute_raw(statement(
                "UPDATE watchlists SET last_item_added_at = CURRENT_TIMESTAMP WHERE id = ?",
                vec![watchlist_id.into()],
            )).await?;
        "#;
        let watched_mistake = r#"
            transaction.execute_raw(statement(
                &format!("UPDATE watchlists SET last_watched_at={NEXT_ROTATION_POSITION} WHERE id=?"),
                vec![watchlist_id.into()],
            )).await?;
        "#;
        let addition_violations =
            check_watchlist_updates("features/watchlists/addition/persist.rs", addition_mistake);
        let watched_violations =
            check_watchlist_updates("features/watchlists/write.rs", watched_mistake);
        assert_eq!(addition_violations.len(), 1);
        assert!(addition_violations[0].contains("update_watchlists"));
        assert!(addition_violations[0].contains("updated_at = CURRENT_TIMESTAMP"));
        assert_eq!(watched_violations.len(), 1);
        assert!(watched_violations[0].contains("update_watchlists"));
    }

    #[test]
    fn rejects_direct_sea_orm_watchlists_updates_outside_storage() {
        let direct_entity_update = r#"
            watchlists::Entity::update_many()
                .col_expr(watchlists::Column::Name, Expr::val("Renamed"))
                .exec(transaction).await?;
        "#;
        let violations =
            check_watchlist_updates("features/watchlists/write.rs", direct_entity_update);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].contains("update_watchlists"));
    }

    #[test]
    fn allows_watchlist_updates_inside_storage_owner() {
        let owner = "watchlists::Entity::update_many().col_expr(watchlists::Column::UpdatedAt, Expr::current_timestamp())";
        assert!(check_watchlist_updates("features/watchlists/storage.rs", owner).is_empty());
    }

    #[test]
    fn rejects_provider_keys_missing_from_compose_v2_environment() {
        let provider_keys = extract_provider_env_keys(&[
            r#"api_key: ApiKey::Environment("TMDB_API_KEY")"#,
            r#"api_key: ApiKey::Environment("RAWG_API_KEY")"#,
            r#"api_key: ApiKey::Environment("GOOGLE_BOOKS_API_KEY")"#,
            r#"api_key: ApiKey::Environment("COMICVINE_API_KEY")"#,
        ]);
        let past_compose = "services:\n  v1:\n    environment:\n      TMDB_API_KEY: ${TMDB_API_KEY:-}\n      RAWG_API_KEY: ${RAWG_API_KEY:-}\n      GOOGLE_BOOKS_API_KEY: ${GOOGLE_BOOKS_API_KEY:-}\n      COMICVINE_API_KEY: ${COMICVINE_API_KEY:-}\n  v2:\n    environment:\n      DATABASE_URL: /app/storage/sqlite.db\n      TMDB_API_KEY: ${TMDB_API_KEY:-}\n    volumes:\n      - database:/app/storage\n";
        let violations = check_compose_provider_keys(&provider_keys, past_compose);
        assert_eq!(violations.len(), 3);
        assert!(violations[0].contains("RAWG_API_KEY"));
        assert!(violations[1].contains("GOOGLE_BOOKS_API_KEY"));
        assert!(violations[2].contains("COMICVINE_API_KEY"));
        assert!(violations[0].contains("services.v2.environment"));
    }

    #[test]
    fn passes_when_every_provider_key_is_forwarded_to_compose_v2_environment() {
        let fixed_compose = "services:\n  v2:\n    environment:\n      TMDB_API_KEY: ${TMDB_API_KEY:-}\n      RAWG_API_KEY: ${RAWG_API_KEY:-}\n    volumes:\n      - database:/app/storage\n";
        let keys = vec!["TMDB_API_KEY".to_owned(), "RAWG_API_KEY".to_owned()];
        assert!(check_compose_provider_keys(&keys, fixed_compose).is_empty());
    }

    #[test]
    fn rejects_top_level_integration_test_files() {
        let entries = vec![
            "integration".to_owned(),
            "browser".to_owned(),
            "watched.rs".to_owned(),
            "browse.rs".to_owned(),
        ];
        let violations = check_integration_test_layout(&entries);
        assert_eq!(violations.len(), 2);
        assert!(violations[0].contains("tests/browse.rs"));
        assert!(violations[1].contains("tests/watched.rs"));
        assert!(violations[0].contains("tests/integration/main.rs"));
    }

    #[test]
    fn allows_nested_test_directories() {
        let entries = vec!["integration".to_owned(), "browser".to_owned()];
        assert!(check_integration_test_layout(&entries).is_empty());
    }
}
