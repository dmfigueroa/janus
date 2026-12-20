use crate::repo::{collect_files, read_text, relative_posix};
use anyhow::Result;
use cssparser::{Parser, Token};
use regex::Regex;
use std::{collections::HashSet, path::Path, sync::OnceLock};

struct TokenRule {
    pattern: Regex,
    token: &'static str,
}

fn token_rules() -> &'static [TokenRule] {
    static RULES: OnceLock<Vec<TokenRule>> = OnceLock::new();
    RULES.get_or_init(|| {
        vec![
            TokenRule {
                pattern: Regex::new(r"\bmin-height:\s*2\.75rem\b").expect("regex"),
                token: "--control-size-lg",
            },
            TokenRule {
                pattern: Regex::new(r"\bmin-width:\s*2\.75rem\b").expect("regex"),
                token: "--control-size-lg",
            },
            TokenRule {
                pattern: Regex::new(r"(?:^|[^a-z-])height:\s*2\.75rem\b").expect("regex"),
                token: "--control-size-lg",
            },
            TokenRule {
                pattern: Regex::new(r"(?:^|[^a-z-])width:\s*2\.75rem\b").expect("regex"),
                token: "--control-size-lg",
            },
            TokenRule {
                pattern: Regex::new(r"\bborder-radius:\s*0\.75rem\b").expect("regex"),
                token: "--radius-control",
            },
            TokenRule {
                pattern: Regex::new(r"\bfont-size:\s*0\.875rem\b").expect("regex"),
                token: "--font-size-sm",
            },
            TokenRule {
                pattern: Regex::new(r"\bfont-size:\s*0\.75rem\b").expect("regex"),
                token: "--font-size-0",
            },
            TokenRule {
                pattern: Regex::new(r"\bfont-weight:\s*500\b").expect("regex"),
                token: "--font-weight-medium",
            },
            TokenRule {
                pattern: Regex::new(r"\bfont-weight:\s*600\b").expect("regex"),
                token: "--font-weight-semibold",
            },
            TokenRule {
                pattern: Regex::new(r"\bfont-weight:\s*700\b").expect("regex"),
                token: "--font-weight-bold",
            },
            TokenRule {
                pattern: Regex::new(r"\bletter-spacing:\s*-0\.025em\b").expect("regex"),
                token: "--letter-spacing-tight",
            },
            TokenRule {
                pattern: Regex::new(r"\bscale\(\s*0\.97\s*\)").expect("regex"),
                token: "--press-scale",
            },
            TokenRule {
                pattern: Regex::new(r"\b(?:transition|animation)[^;]*\b120ms\b").expect("regex"),
                token: "--motion-duration-fast",
            },
            TokenRule {
                pattern: Regex::new(r"\b(?:transition|animation)[^;]*\b150ms\b").expect("regex"),
                token: "--motion-duration",
            },
            TokenRule {
                pattern: Regex::new(r"\b(?:transition|animation)[^;]*\b180ms\b").expect("regex"),
                token: "--motion-duration-dialog",
            },
            TokenRule {
                pattern: Regex::new(r"\b(?:transition|animation)[^;]*\b300ms\b").expect("regex"),
                token: "--motion-duration-nav",
            },
            TokenRule {
                pattern: Regex::new(r"\b(?:transition|animation)[^;]*\b200ms\b").expect("regex"),
                token: "--duration-motion",
            },
            TokenRule {
                pattern: Regex::new(r"\b(?:transition|animation)[^;]*\b160ms\b").expect("regex"),
                token: "--duration-enter",
            },
            TokenRule {
                pattern: Regex::new(r"\b(?:transition|animation)[^;]*\b280ms\b").expect("regex"),
                token: "--duration-drawer",
            },
        ]
    })
}

pub fn check_css_tokens(file_path: &str, source: &str) -> Vec<String> {
    let mut violations = Vec::new();
    for (index, line) in source.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("--") || trimmed.starts_with("/*") || trimmed.starts_with('*') {
            continue;
        }
        let line_number = index + 1;
        for rule in token_rules() {
            if rule.pattern.is_match(line) {
                violations.push(format!(
                    "{file_path}:{line_number}: Use var({}) instead of a bare rem/ms literal that already has a Janus semantic token in :root.",
                    rule.token
                ));
            }
        }
    }
    violations
}

/// Replaces `.stylelintrc.cjs`: enforces `unit-disallowed-list: ["px"]`,
/// `declaration-property-value-disallowed-list` (`transition(-property)?` no `all`,
/// `border(-(top|right|bottom|left))?(-width)?` no `0.0625rem`), and `no-duplicate-selectors`.
pub fn check_css_style(file_path: &str, source: &str) -> Vec<String> {
    let mut parser = Parser::new(source);
    let mut violations = Vec::new();
    scan_block(file_path, source, &mut parser, false, &mut violations);
    violations
}

pub fn check_css_file(file_path: &str, source: &str) -> Vec<String> {
    let mut violations = check_css_style(file_path, source);
    violations.extend(check_css_tokens(file_path, source));
    violations
}

fn scan_block(
    file_path: &str,
    source: &str,
    parser: &mut Parser<'_>,
    inside_style_rule: bool,
    violations: &mut Vec<String>,
) {
    let mut seen_selectors: HashSet<String> = HashSet::new();
    let mut prelude_start = parser.position();
    let mut is_at_rule = false;
    let mut at_rule_name = String::new();
    let mut property_name: Option<String> = None;
    let mut in_declaration_value = false;

    loop {
        let token_start = parser.position();
        let line = parser.current_source_location().line + 1;
        let token = match parser.next_including_whitespace() {
            Ok(token) => token.clone(),
            Err(_) => break,
        };

        match token {
            Token::WhiteSpace(_) => {}
            Token::AtKeyword(ref name) if !in_declaration_value && property_name.is_none() => {
                is_at_rule = true;
                at_rule_name = name.to_ascii_lowercase();
            }
            Token::Dimension {
                value, ref unit, ..
            } => {
                if unit.eq_ignore_ascii_case("px") {
                    violations.push(format!(
                        "{file_path}:{line}: Unexpected unit \"px\" (use relative units instead)."
                    ));
                }
                if in_declaration_value
                    && let Some(property) = property_name.as_deref()
                    && is_border_property(property)
                    && unit.eq_ignore_ascii_case("rem")
                    && (value - 0.0625).abs() < 1e-6
                {
                    violations.push(format!(
                        "{file_path}:{line}: Unexpected value \"0.0625rem\" for \"{property}\" (use hairline border tokens or explicit design rules)."
                    ));
                }
            }
            Token::Ident(ref ident) => {
                if in_declaration_value {
                    if let Some(property) = property_name.as_deref()
                        && is_transition_property(property)
                        && ident.eq_ignore_ascii_case("all")
                    {
                        violations.push(format!(
                            "{file_path}:{line}: Unexpected value \"all\" for \"{property}\"; animate explicit properties instead."
                        ));
                    }
                } else if inside_style_rule && !is_at_rule && property_name.is_none() {
                    let preceding =
                        source[prelude_start.byte_index()..token_start.byte_index()].trim();
                    if preceding.is_empty() {
                        property_name = Some(ident.to_ascii_lowercase());
                    }
                }
            }
            Token::Colon if inside_style_rule && !is_at_rule && property_name.is_some() => {
                in_declaration_value = true;
            }
            Token::Semicolon => {
                prelude_start = parser.position();
                is_at_rule = false;
                at_rule_name.clear();
                property_name = None;
                in_declaration_value = false;
            }
            Token::CurlyBracketBlock => {
                let prelude = source[prelude_start.byte_index()..token_start.byte_index()].trim();
                let child_is_style_rule = if is_at_rule {
                    matches!(at_rule_name.as_str(), "page" | "font-face")
                } else {
                    if !prelude.is_empty() {
                        record_selectors(file_path, line, prelude, &mut seen_selectors, violations);
                    }
                    true
                };
                let is_keyframes = is_at_rule
                    && (at_rule_name == "keyframes" || at_rule_name.ends_with("-keyframes"));
                let _ =
                    parser.parse_nested_block(|nested| -> Result<(), cssparser::ParseError<()>> {
                        if is_keyframes {
                            scan_keyframes_block(file_path, source, nested, violations);
                        } else {
                            scan_block(file_path, source, nested, child_is_style_rule, violations);
                        }
                        Ok(())
                    });
                prelude_start = parser.position();
                is_at_rule = false;
                at_rule_name.clear();
                property_name = None;
                in_declaration_value = false;
            }
            Token::ParenthesisBlock | Token::SquareBracketBlock | Token::Function(_) => {
                let current_property = property_name.clone();
                let current_in_value = in_declaration_value;
                let _ =
                    parser.parse_nested_block(|nested| -> Result<(), cssparser::ParseError<()>> {
                        scan_nested_value(
                            file_path,
                            nested,
                            current_in_value,
                            current_property.as_deref(),
                            violations,
                        );
                        Ok(())
                    });
            }
            _ => {
                if !in_declaration_value {
                    property_name = None;
                }
            }
        }
    }
}

fn scan_keyframes_block(
    file_path: &str,
    source: &str,
    parser: &mut Parser<'_>,
    violations: &mut Vec<String>,
) {
    while let Ok(token) = parser.next_including_whitespace() {
        if let Token::CurlyBracketBlock = token.clone() {
            let _ = parser.parse_nested_block(|nested| -> Result<(), cssparser::ParseError<()>> {
                scan_block(file_path, source, nested, true, violations);
                Ok(())
            });
        }
    }
}

fn scan_nested_value(
    file_path: &str,
    parser: &mut Parser<'_>,
    in_declaration_value: bool,
    property_name: Option<&str>,
    violations: &mut Vec<String>,
) {
    loop {
        let line = parser.current_source_location().line + 1;
        let token = match parser.next_including_whitespace() {
            Ok(token) => token.clone(),
            Err(_) => break,
        };
        match token {
            Token::Dimension {
                value, ref unit, ..
            } => {
                if unit.eq_ignore_ascii_case("px") {
                    violations.push(format!(
                        "{file_path}:{line}: Unexpected unit \"px\" (use relative units instead)."
                    ));
                }
                if in_declaration_value
                    && let Some(property) = property_name
                    && is_border_property(property)
                    && unit.eq_ignore_ascii_case("rem")
                    && (value - 0.0625).abs() < 1e-6
                {
                    violations.push(format!(
                        "{file_path}:{line}: Unexpected value \"0.0625rem\" for \"{property}\"."
                    ));
                }
            }
            Token::ParenthesisBlock | Token::SquareBracketBlock | Token::Function(_) => {
                let _ =
                    parser.parse_nested_block(|nested| -> Result<(), cssparser::ParseError<()>> {
                        scan_nested_value(
                            file_path,
                            nested,
                            in_declaration_value,
                            property_name,
                            violations,
                        );
                        Ok(())
                    });
            }
            _ => {}
        }
    }
}

fn record_selectors(
    file_path: &str,
    line: u32,
    prelude: &str,
    seen_selectors: &mut HashSet<String>,
    violations: &mut Vec<String>,
) {
    let cleaned = strip_css_comments(prelude);
    let normalized_list = split_top_level_commas(&cleaned)
        .into_iter()
        .map(|selector| normalize_selector(&selector))
        .filter(|selector| !selector.is_empty())
        .collect::<Vec<_>>();
    if normalized_list.is_empty() {
        return;
    }
    let key = normalized_list.join(", ");
    if !seen_selectors.insert(key.clone()) {
        violations.push(format!(
            "{file_path}:{line}: Duplicate selector \"{key}\" in the same scope."
        ));
    }
}

fn strip_css_comments(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if index + 1 < bytes.len() && bytes[index] == b'/' && bytes[index + 1] == b'*' {
            index += 2;
            while index + 1 < bytes.len() && !(bytes[index] == b'*' && bytes[index + 1] == b'/') {
                index += 1;
            }
            index = (index + 2).min(bytes.len());
        } else {
            let character = text[index..].chars().next().unwrap_or(' ');
            output.push(character);
            index += character.len_utf8();
        }
    }
    output
}

fn split_top_level_commas(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut depth = 0usize;
    for character in text.chars() {
        match character {
            '(' | '[' => {
                depth += 1;
                current.push(character);
            }
            ')' | ']' => {
                depth = depth.saturating_sub(1);
                current.push(character);
            }
            ',' if depth == 0 => {
                parts.push(std::mem::take(&mut current));
            }
            _ => current.push(character),
        }
    }
    parts.push(current);
    parts
}

fn normalize_selector(selector: &str) -> String {
    selector.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_transition_property(property: &str) -> bool {
    matches!(property, "transition" | "transition-property")
}

fn is_border_property(property: &str) -> bool {
    matches!(
        property,
        "border"
            | "border-width"
            | "border-top"
            | "border-top-width"
            | "border-right"
            | "border-right-width"
            | "border-bottom"
            | "border-bottom-width"
            | "border-left"
            | "border-left-width"
    )
}

pub fn check_repo(repo_root: &Path) -> Result<Vec<String>> {
    let static_directory = repo_root.join("static");
    let css_files = collect_files(&static_directory, |path| {
        let relative = relative_posix(&static_directory, path);
        relative.ends_with(".css") && !relative.starts_with("vendor/")
    })?;
    let mut violations = Vec::new();
    for file_path in css_files {
        let rel = relative_posix(repo_root, &file_path);
        violations.extend(check_css_file(&rel, &read_text(&file_path)?));
    }
    Ok(violations)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bare_rem_and_ms_search_chrome_values() {
        let past_mistake = r#"
.search-form button {
  min-height: 2.75rem;
  border-radius: 0.75rem;
  font-size: 0.875rem;
  transition: transform 120ms ease-out, background-color 150ms ease;
}
"#;
        let violations = check_css_tokens("static/app.css", past_mistake);
        assert!(violations.len() >= 4);
        let joined = violations.join("\n");
        assert!(joined.contains("--control-size-lg"));
        assert!(joined.contains("--radius-control"));
        assert!(joined.contains("--font-size-sm"));
        assert!(joined.contains("--motion-duration-fast"));
    }

    #[test]
    fn allows_values_expressed_through_janus_semantic_tokens() {
        let tokenized = r#"
.search-form button {
  min-height: var(--control-size-lg);
  border-radius: var(--radius-control);
  font-size: var(--font-size-sm);
  transition: transform var(--motion-duration-fast) ease-out;
}
"#;
        assert!(check_css_tokens("static/app.css", tokenized).is_empty());
    }

    #[test]
    fn allows_rem_and_ms_inside_root_custom_properties() {
        let root_tokens = r#"
:root {
  --control-size-lg: calc(var(--size-7) + var(--size-2) + var(--size-1));
  --font-size-sm: 0.875rem;
  --motion-duration-fast: 120ms;
  --radius-control: calc(var(--size-2) + var(--size-1));
  --press-scale: 0.97;
  --letter-spacing-tight: -0.025em;
}
"#;
        assert!(check_css_tokens("static/app.css", root_tokens).is_empty());
    }

    #[test]
    fn rejects_bare_type_and_press_literals() {
        let past_mistake = r#"
.watchlist h1 {
  font-size: 0.75rem;
  font-weight: 600;
  letter-spacing: -0.025em;
}
.watchlist button:active {
  transform: scale(0.97);
}
"#;
        let joined = check_css_tokens("static/app.css", past_mistake).join("\n");
        assert!(joined.contains("--font-size-0"));
        assert!(joined.contains("--font-weight-semibold"));
        assert!(joined.contains("--letter-spacing-tight"));
        assert!(joined.contains("--press-scale"));
    }

    #[test]
    fn stylelint_parity_rejects_px_transition_all_hairline_border_and_duplicate_selectors() {
        let bad_css = r#"
.card {
  padding: 12px;
  transition: all 150ms ease;
  border-bottom: 0.0625rem solid currentColor;
}
.card {
  display: grid;
}
"#;
        let violations = check_css_style("static/app.css", bad_css);
        let joined = violations.join("\n");
        assert!(joined.contains("px"));
        assert!(joined.contains("all"));
        assert!(joined.contains("0.0625rem"));
        assert!(joined.contains("Duplicate selector"));
    }

    #[test]
    fn stylelint_parity_allows_same_selector_in_different_media_scopes() {
        let valid_css = r#"
.card {
  display: grid;
}
@media (min-width: 48rem) {
  .card {
    grid-template-columns: repeat(2, 1fr);
  }
}
"#;
        assert!(check_css_style("static/app.css", valid_css).is_empty());
    }
}
