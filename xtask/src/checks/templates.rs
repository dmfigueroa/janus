use regex::Regex;
use std::{
    collections::{BTreeSet, HashMap},
    sync::OnceLock,
};

const VOID_TAGS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];
const SYNC_REFERENCE: &str =
    r##"templates/rotations-list.html (hx-sync="#lineup-reorder:queue all")"##;

pub fn check_layout_htmx_config(layout_source: &str) -> Vec<String> {
    static META_REGEX: OnceLock<Regex> = OnceLock::new();
    static DISABLE_INHERITANCE: OnceLock<Regex> = OnceLock::new();
    static IMPORT_MAP: OnceLock<Regex> = OnceLock::new();
    static MODULE_SCRIPT: OnceLock<Regex> = OnceLock::new();

    let meta_regex = META_REGEX.get_or_init(|| {
        Regex::new(r#"<meta\b[^>]*name=["']htmx-config["'][^>]*>"#).expect("valid meta regex")
    });
    let disable_regex = DISABLE_INHERITANCE.get_or_init(|| {
        Regex::new(r#""disableInheritance"\s*:\s*true"#).expect("valid disableInheritance regex")
    });
    let import_map_regex = IMPORT_MAP.get_or_init(|| {
        Regex::new(r#"<script\b[^>]*type=["']importmap["']"#).expect("valid importmap regex")
    });
    let module_script_regex = MODULE_SCRIPT.get_or_init(|| {
        Regex::new(r#"<script\b[^>]*type=["']module["']"#).expect("valid module script regex")
    });

    let mut violations = Vec::new();
    let disables_inheritance = meta_regex
        .find(layout_source)
        .is_some_and(|matched| disable_regex.is_match(matched.as_str()));
    if !disables_inheritance {
        violations.push(
            r#"templates/layout.html: Keep <meta name="htmx-config" content='{"disableInheritance":true}' /> so container hx-* attributes never leak into nested controls."#
                .to_owned(),
        );
    }
    if let (Some(import_map), Some(first_module)) = (
        import_map_regex.find(layout_source),
        module_script_regex.find(layout_source),
    ) && first_module.start() < import_map.start()
    {
        violations.push(
            r#"templates/layout.html: Place <script type="importmap"> before every <script type="module"> so WebKit resolves @janus/* bare specifiers."#
                .to_owned(),
        );
    }
    violations
}

pub fn check_refresh_oob_coverage(
    page_name: &str,
    templates_by_name: &HashMap<String, String>,
) -> Vec<String> {
    let Some(page_source) = templates_by_name.get(page_name) else {
        return Vec::new();
    };
    let Some(oob_selectors) = extract_refresh_oob_selectors(page_source) else {
        return Vec::new();
    };
    static MAIN_REGEX: OnceLock<Regex> = OnceLock::new();
    let main_regex =
        MAIN_REGEX.get_or_init(|| Regex::new(r"(?s)<main\b.*?</main>").expect("valid main regex"));
    let stripped = main_regex.replace_all(page_source, "");
    let outside_main = expand_includes(&stripped, templates_by_name, 0);
    extract_pre_rendered_dialog_form_ids(&outside_main)
        .into_iter()
        .filter(|form_id| !oob_selectors.iter().any(|selector| selector == &format!("#{form_id}")))
        .map(|form_id| {
            format!(
                "templates/{page_name}: Pre-rendered sibling dialog form #{form_id} must be listed in #watchlist-refresh hx-select-oob (or loaded on demand as an empty <form id=\"{form_id}\"></form> shell)."
            )
        })
        .collect()
}

pub fn check_disabled_elt(template_name: &str, source: &str) -> Vec<String> {
    static DOUBLE_QUOTE: OnceLock<Regex> = OnceLock::new();
    static SINGLE_QUOTE: OnceLock<Regex> = OnceLock::new();
    let double_regex = DOUBLE_QUOTE.get_or_init(|| {
        Regex::new(r#"\b(?:data-)?hx-disabled-elt\s*=\s*"([^"]*)""#).expect("valid regex")
    });
    let single_regex = SINGLE_QUOTE.get_or_init(|| {
        Regex::new(r"\b(?:data-)?hx-disabled-elt\s*=\s*'([^']*)'").expect("valid regex")
    });

    let mut matches: Vec<(usize, &str)> = double_regex
        .captures_iter(source)
        .filter_map(|captures| Some((captures.get(0)?.start(), captures.get(1)?.as_str())))
        .chain(
            single_regex
                .captures_iter(source)
                .filter_map(|captures| Some((captures.get(0)?.start(), captures.get(1)?.as_str()))),
        )
        .collect();
    matches.sort_by_key(|(start, _)| *start);

    let mut violations = Vec::new();
    for (start, value) in matches {
        if !disabled_elt_uses_find(value) {
            continue;
        }
        let example = disabled_elt_example(owning_element_id(source, start));
        violations.push(format!(
            "templates/{template_name}: hx-disabled-elt \"{value}\" disables only the first match of each find selector because vendored htmx resolves find with querySelector. Replace it with a CSS selector that matches every control, for example {example}, or disable one wrapping <fieldset>."
        ));
    }
    violations
}

pub fn check_lazy_trigger_once(template_name: &str, source: &str) -> Vec<String> {
    static OPEN_TAG: OnceLock<Regex> = OnceLock::new();
    static HX_GET: OnceLock<Regex> = OnceLock::new();
    static BRACKET_FILTER: OnceLock<Regex> = OnceLock::new();
    static ONCE_WORD: OnceLock<Regex> = OnceLock::new();

    let open_tag = OPEN_TAG.get_or_init(|| {
        Regex::new(r#"<[a-zA-Z][\w:-]*(?:\s+(?:[^>"']|"[^"]*"|'[^']*')*)?>"#).expect("valid regex")
    });
    let hx_get = HX_GET.get_or_init(|| Regex::new(r"\b(?:data-)?hx-get\s*=").expect("valid regex"));
    let bracket_filter =
        BRACKET_FILTER.get_or_init(|| Regex::new(r"\[[^\]]*\]").expect("valid regex"));
    let once_word = ONCE_WORD.get_or_init(|| Regex::new(r"\bonce\b").expect("valid regex"));

    let mut violations = Vec::new();
    for matched in open_tag.find_iter(source) {
        let tag = matched.as_str();
        if !hx_get.is_match(tag) {
            continue;
        }
        let Some(value) =
            attribute_value(tag, "hx-trigger").or_else(|| attribute_value(tag, "data-hx-trigger"))
        else {
            continue;
        };
        let without_filters = bracket_filter.replace_all(&value, "");
        if without_filters
            .split(',')
            .any(|part| once_word.is_match(part))
        {
            violations.push(format!(
                "templates/{template_name}: hx-trigger \"{value}\" on an hx-get element permanently disables retries after a transient failure. Replace the once modifier with a boolean DOM-state filter (for example toggle[this.open && !!this.querySelector('.section-loading')] or click[!document.getElementById('...').childElementCount])."
            ));
        }
    }
    violations
}

pub fn dynamic_swap_targets_from_source(source: &str) -> Vec<String> {
    static TARGET_REGEX: OnceLock<Regex> = OnceLock::new();
    let regex = TARGET_REGEX
        .get_or_init(|| Regex::new(r#""(#[A-Za-z][\w-]*)""#).expect("valid target regex"));
    let mut targets = BTreeSet::new();
    for captures in regex.captures_iter(source) {
        if let Some(matched) = captures.get(1) {
            targets.insert(matched.as_str().to_owned());
        }
    }
    targets.into_iter().collect()
}

pub fn check_contained_swap_sync(
    templates_by_name: &HashMap<String, String>,
    dynamic_targets: &[String],
) -> Vec<String> {
    let included = included_template_names(templates_by_name);
    let mut names: Vec<&String> = templates_by_name.keys().collect();
    names.sort();
    let mut violations = Vec::new();
    for template_name in names {
        if included.contains(template_name.as_str()) {
            continue;
        }
        let expanded = expand_includes(
            templates_by_name
                .get(template_name)
                .map(String::as_str)
                .unwrap_or(""),
            templates_by_name,
            0,
        );
        violations.extend(scan_markup(template_name, &expanded, dynamic_targets));
    }
    violations
}

fn expand_includes(
    source: &str,
    templates_by_name: &HashMap<String, String>,
    depth: usize,
) -> String {
    if depth > 4 {
        return source.to_owned();
    }
    static INCLUDE_REGEX: OnceLock<Regex> = OnceLock::new();
    let regex = INCLUDE_REGEX
        .get_or_init(|| Regex::new(r#"\{%\s*include\s+"([^"]+)"\s*%\}"#).expect("valid regex"));
    regex
        .replace_all(source, |captures: &regex::Captures<'_>| {
            let include_name = captures
                .get(1)
                .map(|matched| matched.as_str())
                .unwrap_or("");
            let target = templates_by_name
                .get(include_name)
                .map(String::as_str)
                .unwrap_or("");
            expand_includes(target, templates_by_name, depth + 1)
        })
        .into_owned()
}

fn included_template_names(templates_by_name: &HashMap<String, String>) -> BTreeSet<String> {
    static INCLUDE_REGEX: OnceLock<Regex> = OnceLock::new();
    let regex = INCLUDE_REGEX
        .get_or_init(|| Regex::new(r#"\{%\s*include\s+"([^"]+)"\s*%\}"#).expect("valid regex"));
    let mut names = BTreeSet::new();
    for source in templates_by_name.values() {
        for captures in regex.captures_iter(source) {
            if let Some(matched) = captures.get(1) {
                names.insert(matched.as_str().to_owned());
            }
        }
    }
    names
}

fn extract_refresh_oob_selectors(page_source: &str) -> Option<Vec<String>> {
    static REFRESH_REGEX: OnceLock<Regex> = OnceLock::new();
    let regex = REFRESH_REGEX.get_or_init(|| {
        Regex::new(r#"<[^>]*\bid=["']watchlist-refresh["'][^>]*>"#).expect("valid regex")
    });
    let matched = regex.find(page_source)?.as_str();
    let selectors = attribute_value(matched, "hx-select-oob")
        .map(|value| {
            value
                .split(',')
                .map(|selector| selector.trim().to_owned())
                .filter(|selector| !selector.is_empty())
                .collect()
        })
        .unwrap_or_default();
    Some(selectors)
}

fn extract_pre_rendered_dialog_form_ids(markup_outside_main: &str) -> Vec<String> {
    static DIALOG_REGEX: OnceLock<Regex> = OnceLock::new();
    static FORM_REGEX: OnceLock<Regex> = OnceLock::new();
    let dialog_regex = DIALOG_REGEX
        .get_or_init(|| Regex::new(r"(?s)<dialog\b[^>]*>(.*?)</dialog>").expect("valid regex"));
    let form_regex = FORM_REGEX
        .get_or_init(|| Regex::new(r"(?s)<form\b([^>]*)>(.*?)</form>").expect("valid regex"));

    let mut form_ids = Vec::new();
    for dialog in dialog_regex.captures_iter(markup_outside_main) {
        let body = dialog.get(1).map(|matched| matched.as_str()).unwrap_or("");
        for form in form_regex.captures_iter(body) {
            let attributes = form.get(1).map(|matched| matched.as_str()).unwrap_or("");
            let form_body = form.get(2).map(|matched| matched.as_str()).unwrap_or("");
            if !form_body.trim().is_empty()
                && let Some(form_id) = attribute_value(attributes, "id")
            {
                form_ids.push(form_id);
            }
        }
    }
    form_ids
}

fn disabled_elt_uses_find(value: &str) -> bool {
    value.split(',').any(|part| {
        let token = part.trim();
        token == "find" || token.starts_with("find ")
    })
}

fn owning_element_id(source: &str, index: usize) -> Option<String> {
    let tag_start = source[..index].rfind('<')?;
    let tag_end = source[index..].find('>')? + index;
    attribute_value(&source[tag_start..=tag_end], "id")
}

fn disabled_elt_example(element_id: Option<String>) -> String {
    match element_id {
        Some(id) if !id.is_empty() => format!("\"#{id} input, #{id} button\""),
        _ => "\"#form-id input, #form-id button\"".to_owned(),
    }
}

fn attribute_value(attributes: &str, name: &str) -> Option<String> {
    let bytes = attributes.as_bytes();
    let name_bytes = name.as_bytes();
    let mut index = 0;
    while index + name_bytes.len() < bytes.len() {
        let offset = attributes[index..].find(name)?;
        let pos = index + offset;
        let boundary_before = pos == 0
            || !(bytes[pos - 1].is_ascii_alphanumeric()
                || bytes[pos - 1] == b'-'
                || bytes[pos - 1] == b'_');
        let after_name = pos + name_bytes.len();
        if boundary_before {
            let mut cursor = after_name;
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if cursor < bytes.len() && bytes[cursor] == b'=' {
                cursor += 1;
                while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                    cursor += 1;
                }
                if cursor < bytes.len() && (bytes[cursor] == b'"' || bytes[cursor] == b'\'') {
                    let quote = bytes[cursor];
                    let value_start = cursor + 1;
                    if let Some(rel_end) =
                        bytes[value_start..].iter().position(|byte| *byte == quote)
                    {
                        return Some(attributes[value_start..value_start + rel_end].to_owned());
                    }
                }
            }
        }
        index = after_name;
    }
    None
}

struct Ancestor {
    tag: String,
    id: String,
    classes: Vec<String>,
}

fn scan_markup(template_name: &str, source: &str, dynamic_targets: &[String]) -> Vec<String> {
    let mut ancestors: Vec<Ancestor> = Vec::new();
    let mut violations: Vec<String> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut skipping = String::new();
    let mut cursor = 0;

    while cursor < source.len() {
        let Some(rel_start) = source[cursor..].find('<') else {
            break;
        };
        let start = cursor + rel_start;
        if source[start..].starts_with("<!--") {
            cursor = source[start + 4..]
                .find("-->")
                .map(|end| start + 4 + end + 3)
                .unwrap_or(source.len());
            continue;
        }
        if matches!(source.as_bytes().get(start + 1), Some(b'!' | b'?')) {
            cursor = source[start + 2..]
                .find('>')
                .map(|end| start + 2 + end + 1)
                .unwrap_or(source.len());
            continue;
        }
        let Some(end) = closing_bracket(source, start + 1) else {
            break;
        };
        let raw = &source[start..=end];
        cursor = end + 1;
        visit_tag(
            template_name,
            raw,
            dynamic_targets,
            &mut ancestors,
            &mut skipping,
            &mut violations,
            &mut seen,
        );
    }
    violations
}

fn closing_bracket(source: &str, from: usize) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (offset, byte) in source.as_bytes()[from..].iter().enumerate() {
        if let Some(active) = quote {
            if *byte == active {
                quote = None;
            }
            continue;
        }
        if *byte == b'"' || *byte == b'\'' {
            quote = Some(*byte);
        } else if *byte == b'>' {
            return Some(from + offset);
        }
    }
    None
}

fn visit_tag(
    template_name: &str,
    raw: &str,
    dynamic_targets: &[String],
    ancestors: &mut Vec<Ancestor>,
    skipping: &mut String,
    violations: &mut Vec<String>,
    seen: &mut BTreeSet<String>,
) {
    static TAG_HEAD: OnceLock<Regex> = OnceLock::new();
    let tag_head =
        TAG_HEAD.get_or_init(|| Regex::new(r"^<(/?)([a-zA-Z][\w:-]*)").expect("valid tag regex"));
    let Some(captures) = tag_head.captures(raw) else {
        return;
    };
    let is_close = !captures.get(1).map(|m| m.as_str()).unwrap_or("").is_empty();
    let name = captures
        .get(2)
        .map(|m| m.as_str().to_ascii_lowercase())
        .unwrap_or_default();
    let head_len = captures.get(0).map(|m| m.end()).unwrap_or(0);
    let self_closing = raw.ends_with("/>");
    let end_trim = if self_closing { 2 } else { 1 };
    let attributes = if raw.len() >= head_len + end_trim {
        &raw[head_len..raw.len() - end_trim]
    } else {
        ""
    };

    if !skipping.is_empty() {
        if is_close && name == *skipping {
            skipping.clear();
        }
        return;
    }
    if is_close {
        if let Some(index) = ancestors.iter().rposition(|ancestor| ancestor.tag == name) {
            ancestors.truncate(index);
        }
        return;
    }

    note_request(
        template_name,
        attributes,
        ancestors,
        dynamic_targets,
        violations,
        seen,
    );
    if name == "script" || name == "style" {
        *skipping = name;
        return;
    }
    if self_closing || VOID_TAGS.contains(&name.as_str()) {
        return;
    }
    ancestors.push(Ancestor {
        tag: name,
        id: attribute_value(attributes, "id").unwrap_or_default(),
        classes: attribute_value(attributes, "class")
            .unwrap_or_default()
            .split_whitespace()
            .map(ToOwned::to_owned)
            .collect(),
    });
}

fn note_request(
    template_name: &str,
    attributes: &str,
    ancestors: &[Ancestor],
    dynamic_targets: &[String],
    violations: &mut Vec<String>,
    seen: &mut BTreeSet<String>,
) {
    static REQUEST_ATTR: OnceLock<Regex> = OnceLock::new();
    static SYNC_ATTR: OnceLock<Regex> = OnceLock::new();
    let request_attr = REQUEST_ATTR
        .get_or_init(|| Regex::new(r"\bhx-(?:get|post|put|patch|delete)\s*=").expect("regex"));
    let sync_attr = SYNC_ATTR.get_or_init(|| Regex::new(r"\bhx-sync\s*=").expect("regex"));

    if !request_attr.is_match(attributes) || sync_attr.is_match(attributes) {
        return;
    }
    let Some(target) = attribute_value(attributes, "hx-target") else {
        return;
    };
    if !target_contains_request(&target, ancestors, dynamic_targets) {
        return;
    }
    let action = attribute_value(attributes, "hx-post")
        .or_else(|| attribute_value(attributes, "hx-get"))
        .or_else(|| attribute_value(attributes, "hx-delete"))
        .unwrap_or_else(|| "request".to_owned());
    let message = format!(
        "templates/{template_name}: {action} swaps {target} from inside that target and has no hx-sync. disableInheritance blocks inherited hx-sync, so set hx-sync on this request element. Reference pattern: {SYNC_REFERENCE}."
    );
    if seen.insert(message.clone()) {
        violations.push(message);
    }
}

fn target_contains_request(
    target: &str,
    ancestors: &[Ancestor],
    dynamic_targets: &[String],
) -> bool {
    let selectors: Vec<String> = if !target.contains("{{") {
        target
            .split(',')
            .map(|part| part.trim().to_owned())
            .filter(|part| !part.is_empty())
            .collect()
    } else if target.contains("target") {
        dynamic_targets.to_vec()
    } else {
        Vec::new()
    };

    selectors.iter().any(|selector| {
        if selector.starts_with("find ")
            || selector.starts_with("next ")
            || selector.starts_with("previous ")
            || matches!(selector.as_str(), "find" | "next" | "previous")
        {
            return false;
        }
        let simple = selector
            .strip_prefix("closest ")
            .map(str::trim)
            .unwrap_or(selector.as_str());
        ancestors
            .iter()
            .any(|ancestor| matches_selector(simple, ancestor))
    })
}

fn matches_selector(selector: &str, ancestor: &Ancestor) -> bool {
    if let Some(id) = selector.strip_prefix('#') {
        return ancestor.id == id;
    }
    if let Some(class_name) = selector.strip_prefix('.') {
        return ancestor.classes.iter().any(|class| class == class_name);
    }
    let is_tag_name = selector.starts_with(|character: char| character.is_ascii_alphabetic())
        && selector.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | ':' | '-')
        });
    is_tag_name && ancestor.tag == selector.to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_layout_missing_disable_inheritance() {
        let past_layout = r#"<!doctype html><html><head><meta charset="utf-8" /></head></html>"#;
        assert_eq!(check_layout_htmx_config(past_layout).len(), 1);

        let fixed_layout = r#"<!doctype html><html><head><meta name="htmx-config" content='{"disableInheritance":true}' /></head></html>"#;
        assert!(check_layout_htmx_config(fixed_layout).is_empty());
    }

    #[test]
    fn rejects_module_script_before_importmap() {
        let broken = r#"
          <meta name="htmx-config" content='{"disableInheritance":true}' />
          <script type="module" src="/static/app.js"></script>
          <script type="importmap">{"imports":{"@janus/page-events":"/static/page-events.js"}}</script>
        "#;
        let violations = check_layout_htmx_config(broken);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].contains("importmap"));
        assert!(violations[0].contains("WebKit"));

        let fixed = r#"
          <meta name="htmx-config" content='{"disableInheritance":true}' />
          <script type="importmap">{"imports":{"@janus/page-events":"/static/page-events.js"}}</script>
          <script type="module" src="/static/app.js"></script>
        "#;
        assert!(check_layout_htmx_config(fixed).is_empty());
    }

    #[test]
    fn rejects_unrefreshed_sibling_dialog_forms() {
        let templates = HashMap::from([
            (
                "watchlist.html".to_owned(),
                r##"<main class="watchlist"></main>
                   <span id="watchlist-refresh" hidden hx-get="" hx-target=".watchlist" hx-select=".watchlist" hx-select-oob="#watchlist-form"></span>
                   {% include "watchlist-dialog.html" %}
                   {% include "custom-item-dialog.html" %}
                   {% include "item-edit-dialog.html" %}"##
                    .to_owned(),
            ),
            (
                "watchlist-dialog.html".to_owned(),
                r#"<dialog id="watchlist-dialog"><form id="watchlist-form"><input name="name" /></form></dialog>"#
                    .to_owned(),
            ),
            (
                "custom-item-dialog.html".to_owned(),
                r#"<dialog id="custom-item-dialog"><form id="custom-item-form"><input name="title" /></form></dialog>"#
                    .to_owned(),
            ),
            (
                "item-edit-dialog.html".to_owned(),
                r#"<dialog id="item-edit-dialog"><form id="item-edit-form" class="dialog-form"></form></dialog>"#
                    .to_owned(),
            ),
        ]);
        let violations = check_refresh_oob_coverage("watchlist.html", &templates);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].contains("#custom-item-form"));
        assert!(violations[0].contains("hx-select-oob"));
    }

    #[test]
    fn rejects_hx_disabled_elt_find_selectors() {
        let past_mistake =
            r#"<form id="watchlist-delete-form" hx-disabled-elt="find input, find button"></form>"#;
        let violations = check_disabled_elt("watchlist-delete-form.html", past_mistake);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].contains("querySelector"));
        assert!(
            violations[0].contains("#watchlist-delete-form input, #watchlist-delete-form button")
        );
        assert!(violations[0].contains("<fieldset>"));

        let fixed = r##"<form id="watchlist-delete-form" hx-disabled-elt="#watchlist-delete-form input, #watchlist-delete-form button"></form>"##;
        assert!(check_disabled_elt("watchlist-delete-form.html", fixed).is_empty());

        let search = r##"<form hx-trigger="input changed delay:300ms from:find input[type='search']" hx-disabled-elt="#search input"></form>"##;
        assert!(check_disabled_elt("search-screen.html", search).is_empty());
    }

    #[test]
    fn rejects_hx_trigger_once_on_lazy_hx_get_loaders() {
        let card_menu = r##"
          <button
            type="button"
            hx-get="/watchlists/1/menu"
            hx-trigger="click once"
            hx-target="#card-menu-1"
          ></button>
        "##;
        let section = r##"
          <details
            hx-get="/watchlists/sections/paused"
            hx-trigger="toggle[this.open] once"
            hx-target="#watchlist-section-body-paused"
          ></details>
        "##;
        let card_violations = check_lazy_trigger_once("watchlist-card.html", card_menu);
        let section_violations = check_lazy_trigger_once("watchlist-browse.html", section);
        assert_eq!(card_violations.len(), 1);
        assert!(card_violations[0].contains("transient failure"));
        assert!(card_violations[0].contains("DOM-state filter"));
        assert_eq!(section_violations.len(), 1);
        assert!(
            section_violations[0]
                .contains("toggle[this.open && !!this.querySelector('.section-loading')]")
        );

        let valid = r##"
          <button
            type="button"
            hx-get="/watchlists/1/menu"
            hx-trigger="click[!document.getElementById('card-menu-1')?.childElementCount]"
            hx-target="#card-menu-1"
          ></button>
          <details
            hx-get="/watchlists/sections/paused"
            hx-trigger="toggle[this.open && !!this.querySelector('.section-loading')]"
            hx-target="#watchlist-section-body-paused"
          ></details>
        "##;
        assert!(check_lazy_trigger_once("watchlist-card.html", valid).is_empty());
    }

    #[test]
    fn rejects_contained_swap_without_hx_sync() {
        let past_list = r##"
          <ul id="lineups-list">
            <li>
              <input
                hx-post="/v2/rotations/enable"
                hx-trigger="enable-change"
                hx-target="#lineups-list"
                hx-swap="outerHTML"
                data-lineup-enable
              />
              <button hx-get="/v2/rotations/custom/6/edit" hx-target="#lineup-editor-form" hx-swap="outerHTML">
                Edit
              </button>
            </li>
          </ul>
        "##;
        let templates = HashMap::from([("rotations-list.html".to_owned(), past_list.to_owned())]);
        let violations = check_contained_swap_sync(&templates, &[]);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].contains("templates/rotations-list.html"));
        assert!(violations[0].contains("#lineups-list"));
        assert!(violations[0].contains(r##"hx-sync="#lineup-reorder:queue all""##));

        let fixed = r##"
          <lineup-reorder id="lineup-reorder">
            <form
              hx-post="/rotations/enable"
              hx-target="#lineup-reorder"
              hx-swap="innerHTML"
              hx-sync="#lineup-reorder:queue all"
            ></form>
          </lineup-reorder>
        "##;
        let fixed_templates = HashMap::from([("rotations.html".to_owned(), fixed.to_owned())]);
        assert!(check_contained_swap_sync(&fixed_templates, &[]).is_empty());
    }

    #[test]
    fn rejects_card_action_with_dynamic_target_containing_form() {
        let templates = HashMap::from([
            (
                "watchlists.html".to_owned(),
                r#"<watchlist-browser id="list-requests">{% include "watchlist-browse.html" %}</watchlist-browser>"#
                    .to_owned(),
            ),
            (
                "watchlist-browse.html".to_owned(),
                r#"<div id="watchlist-browse">{% include "watchlist-card.html" %}</div>"#.to_owned(),
            ),
            (
                "watchlist-card.html".to_owned(),
                r#"<form hx-post="/watchlists/1/rotate" hx-target="{{card.target}}" hx-swap="outerHTML"></form>"#
                    .to_owned(),
            ),
        ]);
        let violations = check_contained_swap_sync(
            &templates,
            &["#watchlist-browse".to_owned(), "#watch-now".to_owned()],
        );
        assert_eq!(violations.len(), 1);
        assert!(violations[0].contains("{{card.target}}"));
        assert!(violations[0].contains("rotations-list.html"));
    }

    #[test]
    fn ignores_requests_whose_swap_target_cannot_contain_them() {
        let templates = HashMap::from([
            (
                "notification-oob.html".to_owned(),
                r#"<div id="notification"><form hx-post="/watchlists/1/undo" hx-target="{{undo.target}}" hx-swap="outerHTML"></form></div>"#
                    .to_owned(),
            ),
            (
                "item-edit.html".to_owned(),
                r##"<button hx-get="/edit" hx-target="#item-edit-form" hx-swap="outerHTML">Edit</button>"##
                    .to_owned(),
            ),
            (
                "item-remove-form.html".to_owned(),
                r##"<form id="item-remove-form" hx-post="/remove" hx-target="#item-remove-form" hx-swap="outerHTML"></form>"##
                    .to_owned(),
            ),
        ]);
        assert!(
            check_contained_swap_sync(&templates, &["#watchlist-browse".to_owned()]).is_empty()
        );
    }
}
