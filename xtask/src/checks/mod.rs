pub mod css;
pub mod js_ast;
pub mod module_boundaries;
pub mod rust_invariants;
pub mod rust_size;
pub mod state_machines;
pub mod templates;

use crate::repo::{collect_files, read_text, relative_posix};
use anyhow::{Result, bail};
use std::{collections::HashMap, path::Path};

pub fn check_frontend_repo(repo_root: &Path) -> Result<Vec<String>> {
    let static_directory = repo_root.join("static");
    let templates_directory = repo_root.join("templates");
    let source_directory = repo_root.join("src");

    let scripts = collect_files(&static_directory, |path| {
        let rel = relative_posix(&static_directory, path);
        rel.ends_with(".js") && !rel.starts_with("vendor/")
    })?;
    let template_files = collect_files(&templates_directory, |_| true)?;
    let rust_files = collect_files(&source_directory, |path| {
        path.extension().is_some_and(|ext| ext == "rs")
    })?;

    let mut templates_by_name = HashMap::new();
    for file_path in template_files {
        templates_by_name.insert(
            relative_posix(&templates_directory, &file_path),
            read_text(&file_path)?,
        );
    }

    let mut rust_source = String::new();
    for file_path in rust_files {
        rust_source.push_str(&read_text(&file_path)?);
        rust_source.push('\n');
    }

    let mut violations = Vec::new();
    for script_path in scripts {
        let rel = relative_posix(repo_root, &script_path);
        let source = read_text(&script_path)?;
        violations.extend(js_ast::check_script_source(&rel, &source));
        violations.extend(js_ast::check_parameter_destructuring(&rel, &source));
    }

    let pwa_worker = repo_root.join("pwa/service-worker.js");
    if pwa_worker.is_file() {
        let source = read_text(&pwa_worker)?;
        violations.extend(js_ast::check_parameter_destructuring(
            "pwa/service-worker.js",
            &source,
        ));
    }

    let layout_source = templates_by_name
        .get("layout.html")
        .map(String::as_str)
        .unwrap_or("");
    violations.extend(templates::check_layout_htmx_config(layout_source));

    let mut template_names: Vec<&String> = templates_by_name.keys().collect();
    template_names.sort();
    for name in template_names {
        let source = templates_by_name
            .get(name)
            .map(String::as_str)
            .unwrap_or("");
        violations.extend(templates::check_refresh_oob_coverage(
            name,
            &templates_by_name,
        ));
        violations.extend(templates::check_disabled_elt(name, source));
        violations.extend(templates::check_lazy_trigger_once(name, source));
    }

    let dynamic_targets = templates::dynamic_swap_targets_from_source(&rust_source);
    violations.extend(templates::check_contained_swap_sync(
        &templates_by_name,
        &dynamic_targets,
    ));

    Ok(violations)
}

pub fn run_all_fitness_checks(repo_root: &Path) -> Result<()> {
    let mut violations = Vec::new();
    violations.extend(module_boundaries::check_repo(repo_root)?);
    violations.extend(check_frontend_repo(repo_root)?);
    violations.extend(css::check_repo(repo_root)?);
    violations.extend(rust_size::check_repo(repo_root)?);
    violations.extend(rust_invariants::check_repo(repo_root)?);
    violations.extend(state_machines::check_repo(repo_root)?);

    if !violations.is_empty() {
        for violation in &violations {
            eprintln!("{violation}");
        }
        bail!(
            "Architectural fitness checks found {} violation(s).",
            violations.len()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo;

    #[test]
    fn repo_passes_all_architectural_fitness_checks() {
        let result = run_all_fitness_checks(&repo::root());
        assert!(result.is_ok(), "unexpected repo check failures: {result:?}");
    }
}
