use super::Watchlists;
use crate::{integrations::Providers, sync::InvalidationHub};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use rmcp::{ErrorData, RoleServer, ServerHandler, model::*, service::RequestContext};
use serde_json::Value;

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
            Self::Paged(c) => &c.tool,
            Self::Lineups(c) => &c.tool,
            Self::Batched(c) => &c.tool,
            Self::Media(_, t) | Self::Remove(_, t) | Self::Movement(_, t) | Self::Merge(t) => t,
        }
    }
}

fn routes() -> impl Iterator<Item = Route> {
    paged::contracts()
        .iter()
        .map(Route::Paged)
        .chain(lineups::contracts().iter().map(Route::Lineups))
        .chain(media::tools().iter().map(|(op, t)| Route::Media(*op, t)))
        .chain(batched::contracts().iter().map(Route::Batched))
        .chain(
            remove::tools()
                .iter()
                .map(|(target, t)| Route::Remove(*target, t)),
        )
        .chain(std::iter::once(Route::Merge(merge::tool())))
        .chain(
            movement::tools()
                .iter()
                .map(|(target, t)| Route::Movement(*target, t)),
        )
}

fn route(name: &str) -> Option<Route> {
    routes().find(|route| route.tool().name == name)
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
            tools: routes().map(|r| r.tool().clone()).collect(),
            ..Default::default()
        })
    }
    fn get_tool(&self, name: &str) -> Option<Tool> {
        route(name).map(|r| r.tool().clone())
    }
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let Some(route) = route(&request.name) else {
            return Err(ErrorData::method_not_found::<CallToolRequestMethod>());
        };
        let args = request.arguments.unwrap_or_default();
        let called = match route {
            Route::Paged(c) => paged::call(&self.lists, c, args).await,
            Route::Lineups(c) => lineups::call(&self.lists, c, args).await,
            Route::Batched(c) => batched::call(&self.lists, c, args).await,
            Route::Media(media::MediaTool::Search, _) => {
                media::call_search(&self.providers, args).await
            }
            Route::Media(media::MediaTool::Add, _) => {
                media::call_add(&self.lists, &self.providers, args).await
            }
            Route::Media(media::MediaTool::AddCustom, _) => {
                media::call_add_custom(&self.lists, args).await
            }
            Route::Remove(target, _) => remove::call(&self.lists, target, args).await,
            Route::Movement(target, _) => movement::call(&self.lists, target, args).await,
            Route::Merge(_) => merge::call(&self.lists, args).await,
        };
        if called.is_ok()
            && let Some(scopes) = crate::sync::scopes_for_tool(&request.name)
        {
            self.sync.publish(&scopes);
        }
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
        Ok(response.into())
    }
}

/// Preserve v1's externally visible legacy transport responses around the SDK.
pub async fn compatibility(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let mcp = request.uri().path() == "/mcp";
    let (deleting, posting) = (
        request.method() == axum::http::Method::DELETE,
        request.method() == axum::http::Method::POST,
    );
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
            .is_some_and(|v| v == "text/event-stream")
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
        Err(error)
            if std::iter::successors(std::error::Error::source(&error), |c| c.source())
                .any(|c| c.is::<http_body_util::LengthLimitError>()) =>
        {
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
        .find(|m| m.get("id").is_some() && (m.get("result").is_some() || m.get("error").is_some()))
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

#[cfg(test)]
mod tests {
    #[test]
    fn write_tools_publish_and_read_tools_do_not() {
        let tools: Vec<_> = super::routes().map(|r| r.tool().clone()).collect();
        assert!(!tools.is_empty());
        for tool in tools {
            let read_only = tool
                .annotations
                .as_ref()
                .and_then(|a| a.read_only_hint)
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
