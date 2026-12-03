//! MCP adapter: tool routing, protocol envelopes, and legacy transport shim.

use super::Watchlists;
use crate::integrations::tmdb::TmdbCatalog;
use axum::http::{StatusCode, header};
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    handler::server::tool::{IntoCallToolResult, ToolCallContext, ToolRouter},
    model::*,
    service::RequestContext,
};
use serde::Serialize;
use serde_json::{Map, Value};
use std::sync::Arc;

pub mod batched;
pub mod lineups;
pub mod media;
pub mod merge;
pub mod paged;
pub mod remove;

#[derive(Clone)]
pub struct WatchlistMcp {
    pub(super) lists: Watchlists,
    catalog: Arc<dyn TmdbCatalog>,
    router: ToolRouter<Self>,
}

impl WatchlistMcp {
    pub fn new(lists: Watchlists, catalog: Arc<dyn TmdbCatalog>) -> Self {
        Self {
            lists,
            catalog,
            router: combined_router(),
        }
    }
}

fn combined_router() -> ToolRouter<WatchlistMcp> {
    let mut router = remove::router();
    for route in merge::router() {
        router.add_route(route);
    }
    router
}

pub(super) struct StructuredEnvelope<T>(pub T);

impl<T: Serialize> IntoCallToolResult for StructuredEnvelope<T> {
    fn into_call_tool_result(self) -> Result<CallToolResponse, ErrorData> {
        envelope(
            serde_json::to_value(self.0).map_err(|error| McpCallError::Failure(error.to_string())),
        )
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
    Search,
    Add,
    AddCustom,
}

pub(super) fn object_schema(properties: Value, required: Value) -> Map<String, Value> {
    Map::from_iter([
        ("type".into(), Value::from("object")),
        ("properties".into(), properties),
        ("required".into(), required),
    ])
}

pub(super) fn output_schema(properties: Value, required: Option<Value>) -> Arc<Map<String, Value>> {
    let mut schema = Map::from_iter([
        ("type".into(), Value::from("object")),
        ("properties".into(), properties),
    ]);
    if let Some(required) = required {
        schema.insert("required".into(), required);
    }
    Arc::new(schema)
}

fn tools() -> Vec<Tool> {
    paged::tools()
        .into_iter()
        .chain(lineups::tools())
        .chain(media::tools())
        .chain(batched::tools())
        .collect()
}

fn tool(name: &str) -> Option<Tool> {
    paged::tool(name)
        .or_else(|| lineups::tool(name))
        .or_else(|| media::tool(name))
        .or_else(|| batched::tool(name))
}

fn route(name: &str) -> Option<Route> {
    if media::is_search(name) {
        return Some(Route::Search);
    }
    if media::is_add(name) {
        return Some(Route::Add);
    }
    if media::is_add_custom(name) {
        return Some(Route::AddCustom);
    }
    paged::contract(name)
        .map(Route::Paged)
        .or_else(|| lineups::contract(name).map(Route::Lineups))
        .or_else(|| batched::contract(name).map(Route::Batched))
}

/// Renders a tool call into the protocol envelope v1 exposed.
fn envelope(called: Result<Value, McpCallError>) -> Result<CallToolResponse, ErrorData> {
    match called {
        Ok(data) => {
            let mut response = CallToolResult::structured(data);
            response.result_type = None;
            response.is_error = None;
            Ok(response.into())
        }
        Err(McpCallError::InvalidRequest(message) | McpCallError::Failure(message)) => {
            let mut response = CallToolResult::error(vec![ContentBlock::text(message)]);
            response.result_type = None;
            Ok(response.into())
        }
    }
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
        let mut all = tools();
        all.extend(self.router.list_all());
        Ok(ListToolsResult {
            tools: all,
            ..Default::default()
        })
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.router.get(name).cloned().or_else(|| tool(name))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if self.router.has_route(&request.name) {
            let mut response = self
                .router
                .call(ToolCallContext::new(self, request, context))
                .await?;
            if let CallToolResponse::Complete(result) = &mut response {
                result.result_type = None;
            }
            return Ok(response);
        }
        let Some(route) = route(&request.name) else {
            return Err(ErrorData::method_not_found::<CallToolRequestMethod>());
        };
        let arguments = request.arguments.unwrap_or_default();
        let called = match route {
            Route::Paged(contract) => paged::call(&self.lists, contract, arguments).await,
            Route::Lineups(contract) => lineups::call(&self.lists, contract, arguments).await,
            Route::Batched(contract) => batched::call(&self.lists, contract, arguments).await,
            Route::Search => media::call_search(self.catalog.as_ref(), arguments).await,
            Route::Add => media::call_add(&self.lists, self.catalog.as_ref(), arguments).await,
            Route::AddCustom => media::call_add_custom(&self.lists, arguments).await,
        };
        envelope(called)
    }
}

/// Preserve v1's externally visible legacy transport responses around the SDK.
pub async fn compatibility(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let mcp = request.uri().path() == "/v2/mcp";
    let deleting = request.method() == axum::http::Method::DELETE;
    let posting = request.method() == axum::http::Method::POST;
    let mut response = next.run(request).await;
    if mcp && deleting && response.status() == StatusCode::ACCEPTED {
        *response.status_mut() = StatusCode::OK;
    }
    if mcp && response.status() == StatusCode::NOT_FOUND {
        use axum::response::IntoResponse;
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
    use axum::response::IntoResponse;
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
    let terminal = String::from_utf8_lossy(&bytes)
        .lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .filter_map(|data| serde_json::from_str::<serde_json::Value>(data).ok())
        .find(|message| {
            message.get("id").is_some()
                && (message.get("result").is_some() || message.get("error").is_some())
        });
    let Some(message) = terminal else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "Missing MCP response").into_response();
    };
    parts.headers.insert(
        header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static("application/json"),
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
    let mut source = std::error::Error::source(error);
    while let Some(current) = source {
        if current.is::<http_body_util::LengthLimitError>() {
            return true;
        }
        source = current.source();
    }
    false
}
