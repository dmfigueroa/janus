use crate::repo::{collect_files, read_text, relative_posix};
use anyhow::Result;
use std::path::Path;

const MAX_CODE_LINES: usize = 600;

/// Ratchet-and-pawl line budgets for legacy modules that temporarily exceed `MAX_CODE_LINES`.
/// Keep empty once every module is split to <= 300 code lines.
const LEGACY_LINE_BUDGETS: &[(&str, usize)] = &[];

pub fn count_rust_code_lines(source: &str) -> usize {
    source
        .lines()
        .filter(|line| {
            let trimmed = line.trim();
            !trimmed.is_empty() && !trimmed.starts_with("//")
        })
        .count()
}

fn line_budget_for(relative_path: &str) -> usize {
    LEGACY_LINE_BUDGETS
        .iter()
        .find_map(|(path, limit)| (*path == relative_path).then_some(*limit))
        .unwrap_or(MAX_CODE_LINES)
}

pub fn check_repo(repo_root: &Path) -> Result<Vec<String>> {
    let source_directory = repo_root.join("src");
    let rust_files = collect_files(&source_directory, |path| {
        path.extension().is_some_and(|extension| extension == "rs")
    })?;
    let mut violations = Vec::new();
    for file_path in rust_files {
        let relative_path = relative_posix(&source_directory, &file_path);
        let lines = count_rust_code_lines(&read_text(&file_path)?);
        let limit = line_budget_for(&relative_path);
        if lines > limit {
            violations.push(format!(
                "src/{relative_path}: {lines} code lines exceeds limit of {limit}. Split by responsibility."
            ));
        }
    }
    Ok(violations)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_non_blank_non_line_comment_lines() {
        let source = "\n// comment\n/// doc\nfn alpha() {\n    let x = 1;\n}\n";
        assert_eq!(count_rust_code_lines(source), 3);
    }

    #[test]
    fn enforces_max_code_lines_for_non_legacy_paths() {
        assert_eq!(line_budget_for("features/watchlists/write.rs"), 600);
    }
}
