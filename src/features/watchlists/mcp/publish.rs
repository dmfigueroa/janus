use rmcp::model::Tool;

#[test]
fn write_tools_publish_and_read_tools_do_not() {
    let mut tools: Vec<Tool> = super::routes().map(|route| route.tool().clone()).collect();
    tools.extend(super::remove::router().list_all());
    tools.extend(super::merge::router().list_all());
    tools.extend(super::movement::router().list_all());
    assert!(!tools.is_empty());
    for tool in tools {
        let read_only = tool
            .annotations
            .as_ref()
            .and_then(|annotations| annotations.read_only_hint)
            .unwrap_or_else(|| panic!("{} is missing a read_only hint", tool.name));
        let publishes = crate::sync::scopes_for_tool(tool.name.as_ref()).is_some();
        assert_eq!(publishes, !read_only, "{}", tool.name);
    }
}
