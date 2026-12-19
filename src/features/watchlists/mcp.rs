//! MCP adapter: tool routing, protocol envelopes, and legacy transport shim.

use super::Watchlists;
use crate::integrations::Providers;
use crate::sync::InvalidationHub;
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

#[cfg(test)]
mod publish;

mod batch;
pub mod batched;
mod id_batch;
pub mod lineups;
pub mod media;
pub mod merge;
mod movement;
pub mod paged;
pub mod remove;

#[derive(Clone)]
pub struct WatchlistMcp {
    pub(super) lists: Watchlists,
    providers: Providers,
    sync: InvalidationHub,
    router: ToolRouter<Self>,
}

impl WatchlistMcp {
    pub(crate) fn new(lists: Watchlists, providers: Providers, sync: InvalidationHub) -> Self {
        Self {
            lists,
            providers,
            sync,
            router: remove::router() + merge::router() + movement::router(),
        }
    }

    fn publish_tool(&self, name: &str) {
        if let Some(scopes) = crate::sync::scopes_for_tool(name) {
            self.sync.publish(&scopes);
        }
    }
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
    Media(media::MediaTool, &'static Tool),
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

impl Route {
    fn tool(&self) -> &'static Tool {
        match self {
            Self::Paged(contract) => &contract.tool,
            Self::Lineups(contract) => &contract.tool,
            Self::Media(_, tool) => tool,
            Self::Batched(contract) => &contract.tool,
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
                .map(|(operation, tool)| Route::Media(*operation, tool)),
        )
        .chain(batched::contracts().iter().map(Route::Batched))
}

fn route(name: &str) -> Option<Route> {
    routes().find(|route| route.tool().name == name)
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
        let mut all: Vec<_> = routes().map(|route| route.tool().clone()).collect();
        all.extend(self.router.list_all());
        Ok(ListToolsResult {
            tools: all,
            ..Default::default()
        })
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.router
            .get(name)
            .cloned()
            .or_else(|| route(name).map(|route| route.tool().clone()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let name = request.name.clone();
        let response = if self.router.has_route(&request.name) {
            let mut response = self
                .router
                .call(ToolCallContext::new(self, request, context))
                .await?;
            if let CallToolResponse::Complete(result) = &mut response {
                result.result_type = None;
            }
            response
        } else {
            let Some(route) = route(&name) else {
                return Err(ErrorData::method_not_found::<CallToolRequestMethod>());
            };
            self.call_routed(route, request.arguments.unwrap_or_default())
                .await?
        };
        let is_error = matches!(
            &response,
            CallToolResponse::Complete(result) if result.is_error == Some(true)
        );
        if !is_error {
            self.publish_tool(&name);
        }
        Ok(response)
    }
}

impl WatchlistMcp {
    async fn call_routed(
        &self,
        route: Route,
        arguments: Map<String, Value>,
    ) -> Result<CallToolResponse, ErrorData> {
        let called = match route {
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
        };
        envelope(called)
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
