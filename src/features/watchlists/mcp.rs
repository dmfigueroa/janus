//! MCP adapter: tool routing, protocol envelopes, and legacy transport shim.

use super::Watchlists;
use crate::integrations::Providers;
use crate::sync::InvalidationHub;
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use rmcp::{ErrorData, RoleServer, ServerHandler, model::*, service::RequestContext};
use serde_json::{Map, Value};

mod batch;
pub mod batched;
pub mod lineups;
pub mod media;
mod merge;
mod movement;
pub mod paged;
mod parse;
mod remove;
mod schema;

#[derive(Clone)]
pub struct WatchlistMcp {
    lists: Watchlists,
    providers: Providers,
    sync: InvalidationHub,
}

impl WatchlistMcp {
    pub(crate) fn new(lists: Watchlists, providers: Providers, sync: InvalidationHub) -> Self {
        Self {
            lists,
            providers,
            sync,
        }
    }
}

pub(super) enum McpCallError {
    InvalidRequest(String),
    Failure(String),
}

enum Route {
    Paged(&'static paged::Contract),
    Lineups(&'static lineups::Contract),
    Batched(&'static batched::Contract),
    Media(media::MediaTool, &'static Tool),
    Remove(remove::Target, &'static Tool),
    Movement(movement::Target, &'static Tool),
    Merge(&'static Tool),
}

impl Route {
    fn tool(&self) -> &'static Tool {
        match self {
            Self::Paged(contract) => &contract.tool,
            Self::Lineups(contract) => &contract.tool,
            Self::Batched(contract) => &contract.tool,
            Self::Media(_, tool)
            | Self::Remove(_, tool)
            | Self::Movement(_, tool)
            | Self::Merge(tool) => tool,
        }
    }
}

fn routes() -> impl Iterator<Item = Route> {
    paged::contracts()
        .iter()
        .map(Route::Paged)
        .chain(lineups::contracts().iter().map(Route::Lineups))
        .chain(
            media::tools()
                .iter()
                .map(|(op, tool)| Route::Media(*op, tool)),
        )
        .chain(batched::contracts().iter().map(Route::Batched))
        .chain(
            remove::tools()
                .iter()
                .map(|(target, tool)| Route::Remove(*target, tool)),
        )
        .chain(std::iter::once(Route::Merge(merge::tool())))
        .chain(
            movement::tools()
                .iter()
                .map(|(target, tool)| Route::Movement(*target, tool)),
        )
}

fn route(name: &str) -> Option<Route> {
    routes().find(|route| route.tool().name == name)
}

fn envelope(called: Result<Value, McpCallError>) -> CallToolResponse {
    let mut response = match called {
        Ok(data) => {
            let mut result = CallToolResult::structured(data);
            result.is_error = None;
            result
        }
        Err(McpCallError::InvalidRequest(message) | McpCallError::Failure(message)) => {
            CallToolResult::error(vec![ContentBlock::text(message)])
        }
    };
    response.result_type = None;
    response.into()
}

impl ServerHandler for WatchlistMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("janus", "1.0.0"))
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult {
            tools: routes().map(|route| route.tool().clone()).collect(),
            ..Default::default()
        })
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        route(name).map(|route| route.tool().clone())
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let Some(route) = route(&request.name) else {
            return Err(ErrorData::method_not_found::<CallToolRequestMethod>());
        };
        let arguments = request.arguments.unwrap_or_default();
        let called = self.dispatch(route, arguments).await;
        if called.is_ok()
            && let Some(scopes) = crate::sync::scopes_for_tool(&request.name)
        {
            self.sync.publish(&scopes);
        }
        Ok(envelope(called))
    }
}

impl WatchlistMcp {
    async fn dispatch(
        &self,
        route: Route,
        arguments: Map<String, Value>,
    ) -> Result<Value, McpCallError> {
        match route {
            Route::Paged(contract) => paged::call(&self.lists, contract, arguments).await,
            Route::Lineups(contract) => lineups::call(&self.lists, contract, arguments).await,
            Route::Batched(contract) => batched::call(&self.lists, contract, arguments).await,
            Route::Media(media::MediaTool::Search, _) => {
                media::call_search(&self.providers, arguments).await
            }
            Route::Media(media::MediaTool::Add, _) => {
                media::call_add(&self.lists, &self.providers, arguments).await
            }
            Route::Media(media::MediaTool::AddCustom, _) => {
                media::call_add_custom(&self.lists, arguments).await
            }
            Route::Remove(target, _) => remove::call(&self.lists, target, arguments).await,
            Route::Movement(target, _) => movement::call(&self.lists, target, arguments).await,
            Route::Merge(_) => merge::call(&self.lists, arguments).await,
        }
    }
}

/// Preserve v1's externally visible legacy transport responses around the SDK.
pub async fn compatibility(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let mcp = request.uri().path() == "/mcp";
    let deleting = request.method() == axum::http::Method::DELETE;
    let posting = request.method() == axum::http::Method::POST;
    let mut response = next.run(request).await;
    if mcp && deleting && response.status() == StatusCode::ACCEPTED {
        *response.status_mut() = StatusCode::OK;
    }
    if mcp && response.status() == StatusCode::NOT_FOUND {
        return (StatusCode::NOT_FOUND, "MCP session not found").into_response();
    }
    if mcp
        && posting
        && response
            .headers()
            .get(header::CONTENT_TYPE)
            .is_some_and(|value| value == "text/event-stream")
    {
        return legacy_json_response(response).await;
    }
    response
}

const MCP_SSE_BODY_LIMIT: usize = 8 * 1024 * 1024;

pub async fn legacy_json_response(response: axum::response::Response) -> axum::response::Response {
    let (mut parts, body) = response.into_parts();
    let bytes = match axum::body::to_bytes(body, MCP_SSE_BODY_LIMIT).await {
        Ok(bytes) => bytes,
        Err(error) if length_limit_exceeded(&error) => {
            return (StatusCode::PAYLOAD_TOO_LARGE, "MCP response exceeds 8 MiB").into_response();
        }
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to read MCP response",
            )
                .into_response();
        }
    };
    let Some(message) = String::from_utf8_lossy(&bytes)
        .lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .filter_map(|data| serde_json::from_str::<Value>(data).ok())
        .find(|message| {
            message.get("id").is_some()
                && (message.get("result").is_some() || message.get("error").is_some())
        })
    else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "Missing MCP response").into_response();
    };
    parts.headers.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/json"),
    );
    for key in [
        header::CONTENT_LENGTH,
        header::CACHE_CONTROL,
        header::CONNECTION,
    ] {
        parts.headers.remove(key);
    }
    axum::response::Response::from_parts(parts, axum::body::Body::from(message.to_string()))
}

fn length_limit_exceeded(error: &dyn std::error::Error) -> bool {
    std::iter::successors(error.source(), |current| current.source())
        .any(|current| current.is::<http_body_util::LengthLimitError>())
}

#[cfg(test)]
mod tests {
    #[test]
    fn write_tools_publish_and_read_tools_do_not() {
        let tools: Vec<_> = super::routes().map(|route| route.tool().clone()).collect();
        assert!(!tools.is_empty());
        for tool in tools {
            let read_only = tool
                .annotations
                .as_ref()
                .and_then(|annotations| annotations.read_only_hint)
                .unwrap_or_else(|| panic!("{} is missing a read_only hint", tool.name));
            assert_eq!(
                crate::sync::scopes_for_tool(tool.name.as_ref()).is_some(),
                !read_only,
                "{}",
                tool.name
            );
        }
    }
}
