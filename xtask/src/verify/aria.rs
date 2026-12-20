use anyhow::{Result, bail};
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AxNode {
    pub node_id: String,
    #[serde(default)]
    pub ignored: bool,
    pub role: Option<AxValue>,
    pub name: Option<AxValue>,
    pub value: Option<AxValue>,
    #[serde(default)]
    pub properties: Vec<AxProperty>,
    #[serde(default)]
    pub child_ids: Vec<String>,
    #[serde(rename = "backendDOMNodeId")]
    pub backend_dom_node_id: Option<i64>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct AxValue {
    pub value: Option<serde_json::Value>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct AxProperty {
    pub name: String,
    pub value: AxValue,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoleQuery {
    pub role: String,
    pub name: Option<String>,
    pub exact: bool,
}

pub fn parse_role_target(expression: &str) -> Result<RoleQuery> {
    let (cleaned, exact) = match expression.strip_suffix(",exact") {
        Some(prefix) => (prefix, true),
        None => (expression, false),
    };
    if let Some((role_part, name_part)) = cleaned.split_once(",name=") {
        let role = role_part.trim();
        if role.is_empty() {
            bail!(
                "Invalid role target \"{expression}\". Use \"role=<role>,name=<accessible name>\"."
            );
        }
        Ok(RoleQuery {
            role: role.to_ascii_lowercase(),
            name: Some(name_part.to_owned()),
            exact,
        })
    } else {
        let role = cleaned.trim();
        if role.is_empty() || role.contains(',') {
            bail!(
                "Invalid role target \"{expression}\". Use \"role=<role>,name=<accessible name>\"."
            );
        }
        Ok(RoleQuery {
            role: role.to_ascii_lowercase(),
            name: None,
            exact,
        })
    }
}

pub fn find_role_backend_nodes(nodes: &[AxNode], query: &RoleQuery) -> Vec<i64> {
    nodes
        .iter()
        .filter(|node| !node.ignored)
        .filter(|node| node_matches_role(node, query))
        .filter_map(|node| node.backend_dom_node_id)
        .collect()
}

fn node_matches_role(node: &AxNode, query: &RoleQuery) -> bool {
    let Some(role) = ax_string(node.role.as_ref()) else {
        return false;
    };
    if !roles_match(&role, &query.role) {
        return false;
    }
    let Some(expected_name) = query.name.as_deref() else {
        return true;
    };
    let actual_name = ax_string(node.name.as_ref()).unwrap_or_default();
    if query.exact {
        actual_name == expected_name
    } else {
        actual_name
            .to_ascii_lowercase()
            .contains(&expected_name.to_ascii_lowercase())
    }
}

fn roles_match(cdp_role: &str, requested_role: &str) -> bool {
    let normalized = cdp_role.to_ascii_lowercase();
    if normalized == requested_role {
        return true;
    }
    matches!(
        (normalized.as_str(), requested_role),
        ("rootwebarea", "document")
            | ("disclosuretriangle", "button")
            | (
                "popupbutton"
                    | "comboboxgrouping"
                    | "comboboxmenu"
                    | "comboboxselect"
                    | "textfieldwithcombobox",
                "combobox"
            )
            | ("textfield", "textbox")
            | ("sectionheader", "banner")
            | ("sectionfooter", "contentinfo")
            | ("image", "img")
    )
}

pub fn format_aria_snapshot(nodes: &[AxNode], root_backend_node_id: Option<i64>) -> String {
    let by_id: HashMap<&str, &AxNode> = nodes
        .iter()
        .map(|node| (node.node_id.as_str(), node))
        .collect();
    let root = match root_backend_node_id {
        Some(target_id) => nodes
            .iter()
            .find(|node| node.backend_dom_node_id == Some(target_id)),
        None => nodes.first(),
    };
    let Some(root) = root else {
        return String::new();
    };
    let mut lines = Vec::new();
    render_node(root, &by_id, 0, &mut lines);
    lines.join("\n")
}

fn render_node(
    node: &AxNode,
    by_id: &HashMap<&str, &AxNode>,
    depth: usize,
    lines: &mut Vec<String>,
) {
    let role = ax_string(node.role.as_ref()).unwrap_or_default();
    let name = ax_string(node.name.as_ref()).unwrap_or_default();
    let is_structural = node.ignored
        || matches!(
            role.as_str(),
            "RootWebArea"
                | "none"
                | "generic"
                | "InlineTextBox"
                | "LineBreak"
                | "LayoutTable"
                | "LayoutTableRow"
                | "LayoutTableCell"
        );

    if is_structural {
        for child_id in &node.child_ids {
            if let Some(child) = by_id.get(child_id.as_str()) {
                render_node(child, by_id, depth, lines);
            }
        }
        return;
    }

    if role == "StaticText" {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            lines.push(format!(
                "{}- text: {}",
                "  ".repeat(depth),
                quote_yaml(trimmed)
            ));
        }
        return;
    }

    let label = normalized_snapshot_role(&role);
    let mut line = format!("{}- {label}", "  ".repeat(depth));
    if !name.trim().is_empty() {
        line.push(' ');
        line.push_str(&quote_yaml(name.trim()));
    }
    for attr in snapshot_attributes(node) {
        line.push(' ');
        line.push_str(&attr);
    }

    let mut child_lines = Vec::new();
    for child_id in &node.child_ids {
        if let Some(child) = by_id.get(child_id.as_str()) {
            render_node(child, by_id, depth + 1, &mut child_lines);
        }
    }

    // Avoid redundant single StaticText child that merely repeats the element's accessible name.
    if child_lines.len() == 1
        && !name.trim().is_empty()
        && child_lines[0].trim() == format!("- text: {}", quote_yaml(name.trim()))
    {
        child_lines.clear();
    }

    if !child_lines.is_empty() {
        line.push(':');
    }
    lines.push(line);
    lines.extend(child_lines);
}

fn normalized_snapshot_role(cdp_role: &str) -> String {
    match cdp_role {
        "image" => "img".to_owned(),
        "TextField" => "textbox".to_owned(),
        "DisclosureTriangle" => "button".to_owned(),
        "ComboBoxSelect" | "ComboBoxMenuButton" | "PopUpButton" => "combobox".to_owned(),
        other => other.to_ascii_lowercase(),
    }
}

fn snapshot_attributes(node: &AxNode) -> Vec<String> {
    let mut attributes = Vec::new();
    for property in &node.properties {
        match (property.name.as_str(), property.value.value.as_ref()) {
            ("level", Some(serde_json::Value::Number(level))) => {
                attributes.push(format!("[level={level}]"));
            }
            ("checked", Some(serde_json::Value::String(state))) if state == "true" => {
                attributes.push("[checked]".to_owned());
            }
            ("checked", Some(serde_json::Value::Bool(true))) => {
                attributes.push("[checked]".to_owned());
            }
            ("expanded", Some(serde_json::Value::Bool(true))) => {
                attributes.push("[expanded]".to_owned());
            }
            ("disabled", Some(serde_json::Value::Bool(true))) => {
                attributes.push("[disabled]".to_owned());
            }
            ("pressed", Some(serde_json::Value::String(state))) if state == "true" => {
                attributes.push("[pressed]".to_owned());
            }
            ("selected", Some(serde_json::Value::Bool(true))) => {
                attributes.push("[selected]".to_owned());
            }
            _ => {}
        }
    }
    if let Some(value) = ax_string(node.value.as_ref())
        && !value.is_empty()
    {
        attributes.push(format!("[value={}]", quote_yaml(&value)));
    }
    attributes
}

fn ax_string(value: Option<&AxValue>) -> Option<String> {
    match value?.value.as_ref()? {
        serde_json::Value::String(text) => Some(text.clone()),
        serde_json::Value::Number(number) => Some(number.to_string()),
        serde_json::Value::Bool(boolean) => Some(boolean.to_string()),
        _ => None,
    }
}

fn quote_yaml(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| format!("\"{value}\""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_role_targets_with_optional_name_and_exact() {
        assert_eq!(
            parse_role_target("searchbox,name=Search watchlists").unwrap(),
            RoleQuery {
                role: "searchbox".to_owned(),
                name: Some("Search watchlists".to_owned()),
                exact: false,
            }
        );
        assert_eq!(
            parse_role_target("button,name=Save,exact").unwrap(),
            RoleQuery {
                role: "button".to_owned(),
                name: Some("Save".to_owned()),
                exact: true,
            }
        );
        assert_eq!(
            parse_role_target("dialog").unwrap(),
            RoleQuery {
                role: "dialog".to_owned(),
                name: None,
                exact: false,
            }
        );
    }

    #[test]
    fn formats_ax_tree_as_clean_aria_snapshot() {
        let nodes: Vec<AxNode> = serde_json::from_value(json!([
            {
                "nodeId": "1",
                "ignored": false,
                "role": { "value": "RootWebArea" },
                "childIds": ["2", "3"]
            },
            {
                "nodeId": "2",
                "ignored": false,
                "role": { "value": "heading" },
                "name": { "value": "My Lists" },
                "properties": [{ "name": "level", "value": { "value": 1 } }],
                "childIds": ["4"]
            },
            {
                "nodeId": "4",
                "ignored": false,
                "role": { "value": "StaticText" },
                "name": { "value": "My Lists" }
            },
            {
                "nodeId": "3",
                "ignored": false,
                "role": { "value": "button" },
                "name": { "value": "Create New List" },
                "backendDOMNodeId": 42
            }
        ]))
        .unwrap();

        let snapshot = format_aria_snapshot(&nodes, None);
        assert_eq!(
            snapshot,
            "- heading \"My Lists\" [level=1]\n- button \"Create New List\""
        );

        let query = parse_role_target("button,name=Create New List").unwrap();
        assert_eq!(find_role_backend_nodes(&nodes, &query), vec![42]);
    }
}
