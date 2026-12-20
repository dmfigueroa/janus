use crate::repo::{collect_files, read_text, relative_posix};
use anyhow::Result;
use oxc_allocator::Allocator;
use oxc_ast::ast::Statement;
use oxc_parser::Parser;
use oxc_span::SourceType;
use regex::Regex;
use std::{path::Path, sync::OnceLock};

fn script_tag_regex() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"<script\b([^>]*)>").expect("valid script regex"))
}

fn type_module_regex() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r#"\btype\s*=\s*["']module["']"#).expect("valid type=module regex")
    })
}

pub fn asset_constant_name(asset_path: &str) -> String {
    let normalized: String = asset_path
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("{normalized}_URL")
}

pub fn is_referenced_as_module(template_sources: &str, asset_path: &str) -> bool {
    let marker = format!("::{}", asset_constant_name(asset_path));
    script_tag_regex()
        .captures_iter(template_sources)
        .filter_map(|captures| captures.get(1).map(|matched| matched.as_str()))
        .any(|attributes| type_module_regex().is_match(attributes) && attributes.contains(&marker))
}

pub fn has_module_syntax(source: &str) -> bool {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::mjs()).parse();
    parsed.program.body.iter().any(|statement| {
        matches!(
            statement,
            Statement::ImportDeclaration(_)
                | Statement::ExportAllDeclaration(_)
                | Statement::ExportDefaultDeclaration(_)
                | Statement::ExportNamedDeclaration(_)
        )
    })
}

pub fn check_repo(repo_root: &Path) -> Result<Vec<String>> {
    let static_directory = repo_root.join("static");
    let templates_directory = repo_root.join("templates");
    let browser_scripts = collect_files(&static_directory, |path| {
        let rel = relative_posix(&static_directory, path);
        rel.ends_with(".js") && !rel.starts_with("vendor/")
    })?;
    let template_files = collect_files(&templates_directory, |_| true)?;
    let mut template_sources = String::new();
    for template_path in &template_files {
        template_sources.push_str(&read_text(template_path)?);
        template_sources.push('\n');
    }

    let mut invalid_paths = Vec::new();
    for script_path in &browser_scripts {
        let source = read_text(script_path)?;
        let asset_path = relative_posix(&static_directory, script_path);
        if !is_referenced_as_module(&template_sources, &asset_path) && !has_module_syntax(&source) {
            invalid_paths.push(relative_posix(repo_root, script_path));
        }
    }

    if invalid_paths.is_empty() {
        Ok(Vec::new())
    } else {
        Ok(vec![format!(
            "Load every first-party V2 browser JavaScript asset with type=\"module\" or give it ES module imports/exports: {}",
            invalid_paths.join(", ")
        )])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_first_party_script_loaded_without_module_semantics() {
        assert!(!is_referenced_as_module(
            r#"<script defer src="{{ crate::assets::BROWSE_JS_URL }}"></script>"#,
            "browse.js",
        ));
    }

    #[test]
    fn accepts_first_party_script_loaded_as_module() {
        assert!(is_referenced_as_module(
            r#"<script type="module" src="{{ crate::assets::BROWSE_JS_URL }}"></script>"#,
            "browse.js",
        ));
    }

    #[test]
    fn recognizes_imported_helpers_through_es_module_syntax() {
        assert!(has_module_syntax("export class WatchlistReorderGroups {}"));
    }

    #[test]
    fn rejects_former_global_class_when_loaded_as_classic_script() {
        let former_helper = "window.WatchlistReorderGroups = class {};";
        assert!(!is_referenced_as_module(
            r#"<script defer src="groups.js"></script>"#,
            "groups.js",
        ));
        assert!(!has_module_syntax(former_helper));
    }
}
