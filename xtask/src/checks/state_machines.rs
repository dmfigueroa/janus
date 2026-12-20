use crate::repo::{collect_files, read_text, relative_posix};
use anyhow::Result;
use regex::Regex;
use std::{collections::HashMap, path::Path, sync::OnceLock};

const SEARCH_ROOTS: &[&str] = &["src", "static", "templates", "pwa"];
const SKIP_PREFIXES: &[&str] = &["static/vendor/"];

struct Rule {
    id: &'static str,
    pattern: Regex,
    unless: Option<Regex>,
    message: &'static str,
}

struct RequiredPattern {
    path: &'static str,
    pattern: Regex,
    message: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub id: String,
    pub path: String,
    pub message: String,
}

fn rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        vec![
            Rule {
                id: "paired-merge-mode-bools",
                pattern: Regex::new(r"\bmode_new:\s*bool\b|\bmode_existing:\s*bool\b")
                    .expect("valid regex"),
                unless: None,
                message: "Merge destination is still a pair of inverted booleans.",
            },
            Rule {
                id: "string-dialog-mode",
                pattern: Regex::new(r"(?s)struct WatchlistForm \{.*\bmode:\s*&'static str\b")
                    .expect("valid regex"),
                unless: None,
                message: "Dialog mode is still a string instead of a named type.",
            },
            Rule {
                id: "watch-now-option-plus-vec",
                pattern: Regex::new(r"(?s)struct WatchNowView \{.*stage:\s*Option<")
                    .expect("valid regex"),
                unless: None,
                message: "Watch Now view still reconstructs Empty/Stage/Picker from Option plus Vec.",
            },
            Rule {
                id: "lineup-editor-is-edit-bool",
                pattern: Regex::new(r"\bis_edit:\s*bool\b").expect("valid regex"),
                unless: None,
                message: "Lineup editor create/edit is still a bool.",
            },
            Rule {
                id: "browse-is-search-bool",
                pattern: Regex::new(r"(?s)struct BrowseView \{.*\bis_search:\s*bool\b")
                    .expect("valid regex"),
                unless: None,
                message: "Browse home/search is still a bool instead of BrowseMode.",
            },
            Rule {
                id: "card-surface-string",
                pattern: Regex::new(r"(?s)struct BrowseCard \{.*\bsurface:\s*&'static str\b")
                    .expect("valid regex"),
                unless: None,
                message: "Card surface is still a string instead of WatchlistSurface.",
            },
            Rule {
                id: "lineup-editor-surface-string",
                pattern: Regex::new(
                    r"(?s)struct LineupEditorView \{.*\bsurface:\s*(String|&'static str)\b",
                )
                .expect("valid regex"),
                unless: None,
                message: "Lineup editor surface is still a string instead of a named type.",
            },
            Rule {
                id: "reorder-busy-dragging-flags",
                pattern: Regex::new(r"this\.busy\s*=|this\.dragging\s*=").expect("valid regex"),
                unless: None,
                message: "Watchlist reorder still stores busy and dragging as parallel flags.",
            },
            Rule {
                id: "lineup-reorder-busy-flag",
                pattern: Regex::new(r"#busy\s*=").expect("valid regex"),
                unless: None,
                message: "Lineup reorder still stores busy as a boolean instead of a named phase.",
            },
            Rule {
                id: "merge-selecting-without-phase",
                pattern: Regex::new(r"class WatchlistMerge").expect("valid regex"),
                unless: Some(Regex::new(r"MERGE_PHASE").expect("valid regex")),
                message: "Merge selection toggles data-selecting without a named phase.",
            },
            Rule {
                id: "live-sync-deferred-bool",
                pattern: Regex::new(r"\brefreshWhileEditing\b").expect("valid regex"),
                unless: None,
                message: "Live sync still holds deferred refresh in a boolean.",
            },
            Rule {
                id: "live-sync-raw-delivery-string",
                pattern: Regex::new(r#"refreshDelivery\s*=\s*"(held|live)""#).expect("valid regex"),
                unless: None,
                message: "Live sync still assigns a raw delivery string instead of REFRESH_DELIVERY.",
            },
            Rule {
                id: "pwa-reload-bool",
                pattern: Regex::new(r"\breloadRequested\b").expect("valid regex"),
                unless: None,
                message: "PWA update still uses reloadRequested instead of a named phase.",
            },
            Rule {
                id: "sheet-swipe-dragging-bool",
                pattern: Regex::new(r"dragging:\s*false|state\.dragging\s*=").expect("valid regex"),
                unless: None,
                message: "Search sheet swipe still uses a dragging boolean instead of a named phase.",
            },
        ]
    })
}

fn required_patterns() -> &'static [RequiredPattern] {
    static REQUIRED: OnceLock<Vec<RequiredPattern>> = OnceLock::new();
    REQUIRED.get_or_init(|| {
        vec![
            RequiredPattern {
                path: "src/features/watchlists/dialog.rs",
                pattern: Regex::new(r"enum WatchlistDialogMode").expect("valid regex"),
                message: "WatchlistDialogMode is missing.",
            },
            RequiredPattern {
                path: "src/features/watchlists/merge_web/present.rs",
                pattern: Regex::new(r"enum MergeDestinationMode").expect("valid regex"),
                message: "MergeDestinationMode is missing.",
            },
            RequiredPattern {
                path: "src/features/lineups/view.rs",
                pattern: Regex::new(r"enum WatchNowView").expect("valid regex"),
                message: "WatchNowView is missing.",
            },
            RequiredPattern {
                path: "src/features/watchlists/browse/mod.rs",
                pattern: Regex::new(r"enum BrowseMode").expect("valid regex"),
                message: "BrowseMode is missing.",
            },
            RequiredPattern {
                path: "src/features/watchlists/surface.rs",
                pattern: Regex::new(r"enum WatchlistSurface").expect("valid regex"),
                message: "WatchlistSurface is missing.",
            },
            RequiredPattern {
                path: "src/features/lineups/manage_view.rs",
                pattern: Regex::new(r"enum LineupEditorSurface").expect("valid regex"),
                message: "LineupEditorSurface is missing.",
            },
            RequiredPattern {
                path: "static/watchlist-merge.js",
                pattern: Regex::new(r"const MERGE_PHASE").expect("valid regex"),
                message: "MERGE_PHASE is missing.",
            },
            RequiredPattern {
                path: "static/watchlist-reorder.js",
                pattern: Regex::new(r"const REORDER_PHASE").expect("valid regex"),
                message: "REORDER_PHASE is missing.",
            },
            RequiredPattern {
                path: "static/lineups-manage.js",
                pattern: Regex::new(r"const LINEUP_REORDER_PHASE").expect("valid regex"),
                message: "LINEUP_REORDER_PHASE is missing.",
            },
            RequiredPattern {
                path: "static/live-sync.js",
                pattern: Regex::new(r"const REFRESH_DELIVERY").expect("valid regex"),
                message: "REFRESH_DELIVERY is missing.",
            },
            RequiredPattern {
                path: "static/pwa.js",
                pattern: Regex::new(r"const UPDATE_PHASE").expect("valid regex"),
                message: "UPDATE_PHASE is missing.",
            },
            RequiredPattern {
                path: "static/search-sheet-swipe.js",
                pattern: Regex::new(r"const SWIPE_PHASE").expect("valid regex"),
                message: "SWIPE_PHASE is missing.",
            },
        ]
    })
}

fn should_scan(relative_path: &str) -> bool {
    if SKIP_PREFIXES
        .iter()
        .any(|prefix| relative_path.starts_with(prefix))
    {
        return false;
    }
    relative_path.ends_with(".rs")
        || relative_path.ends_with(".js")
        || relative_path.ends_with(".html")
}

pub fn find_implicit_state_machines(relative_path: &str, source: &str) -> Vec<Finding> {
    rules()
        .iter()
        .filter(|rule| {
            rule.pattern.is_match(source)
                && !rule
                    .unless
                    .as_ref()
                    .is_some_and(|unless| unless.is_match(source))
        })
        .map(|rule| Finding {
            id: rule.id.to_owned(),
            path: relative_path.to_owned(),
            message: rule.message.to_owned(),
        })
        .collect()
}

pub fn check_repo(repo_root: &Path) -> Result<Vec<String>> {
    let mut sources = HashMap::new();
    let mut findings = Vec::new();
    for root_name in SEARCH_ROOTS {
        let directory = repo_root.join(root_name);
        for file_path in collect_files(&directory, |_| true)? {
            let relative_path = relative_posix(repo_root, &file_path);
            if !should_scan(&relative_path) {
                continue;
            }
            let source = read_text(&file_path)?;
            findings.extend(find_implicit_state_machines(&relative_path, &source));
            sources.insert(relative_path, source);
        }
    }
    for required in required_patterns() {
        let matches = sources
            .get(required.path)
            .is_some_and(|source| required.pattern.is_match(source));
        if !matches {
            findings.push(Finding {
                id: format!("missing-{}", required.path),
                path: required.path.to_owned(),
                message: required.message.to_owned(),
            });
        }
    }
    Ok(findings
        .into_iter()
        .map(|finding| format!("{}: {}: {}", finding.path, finding.id, finding.message))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_merge_destination_bools() {
        let findings = find_implicit_state_machines(
            "src/features/watchlists/merge_web/present.rs",
            "mode_new: bool,\nmode_existing: bool,\n",
        );
        assert!(
            findings
                .iter()
                .any(|finding| finding.id == "paired-merge-mode-bools")
        );
    }

    #[test]
    fn accepts_named_merge_destination_mode() {
        let findings = find_implicit_state_machines(
            "src/features/watchlists/merge_web/present.rs",
            "destination: MergeDestinationMode,\n",
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn flags_browse_is_search_bool() {
        let findings = find_implicit_state_machines(
            "src/features/watchlists/browse/mod.rs",
            "struct BrowseView {\n    is_search: bool,\n}\n",
        );
        assert!(
            findings
                .iter()
                .any(|finding| finding.id == "browse-is-search-bool")
        );
    }
}
