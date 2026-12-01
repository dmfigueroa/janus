//! MCP adapter: tool routing, protocol envelopes, and legacy transport shim.

use super::Watchlists;
use crate::integrations::tmdb::TmdbCatalog;
use axum::http::{StatusCode, header};
use rmcp::{ErrorData, RoleServer, ServerHandler, model::*, service::RequestContext};
use serde_json::{Map, Value};
use std::sync::Arc;

pub mod batched;
pub mod media;
pub mod paged;

#[derive(Clone)]
pub struct WatchlistMcp {
    lists: Watchlists,
    catalog: Arc<dyn TmdbCatalog>,
}

impl WatchlistMcp {
    pub fn new(lists: Watchlists, catalog: Arc<dyn TmdbCatalog>) -> Self {
        Self { lists, catalog }
    }
}

pub(super) enum McpCallError {
    InvalidRequest(String),
    Failure(String),
}

enum Route {
    Paged(&'static paged::Contract),
    Batched(&'static batched::Contract),
    Search,
    Add,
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
        .chain(media::tools())
        .chain(batched::tools())
        .collect()
}

fn tool(name: &str) -> Option<Tool> {
    paged::tool(name)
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
    paged::contract(name)
        .map(Route::Paged)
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
        Ok(ListToolsResult {
            tools: tools(),
            ..Default::default()
        })
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        tool(name)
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
        let called = match route {
            Route::Paged(contract) => paged::call(&self.lists, contract, arguments).await,
            Route::Batched(contract) => batched::call(&self.lists, contract, arguments).await,
            Route::Search => media::call_search(self.catalog.as_ref(), arguments).await,
            Route::Add => media::call_add(&self.lists, self.catalog.as_ref(), arguments).await,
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

async fn legacy_json_response(response: axum::response::Response) -> axum::response::Response {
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

#[cfg(test)]
mod legacy_mcp_response_tests {
    use super::{StatusCode, header, legacy_json_response};

    const EIGHT_MIB: usize = 8 * 1024 * 1024;

    fn event_stream(bytes: Vec<u8>) -> axum::response::Response {
        axum::response::Response::builder()
            .header(header::CONTENT_TYPE, "text/event-stream")
            .body(axum::body::Body::from(bytes))
            .expect("event stream response")
    }

    async fn text(response: axum::response::Response) -> String {
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("read test response");
        String::from_utf8(bytes.to_vec()).expect("utf-8 test response")
    }

    #[tokio::test]
    async fn sse_body_over_8_mib_is_rejected() {
        let response = legacy_json_response(event_stream(vec![b'x'; EIGHT_MIB + 1])).await;
        let status = response.status();
        let body = text(response).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");
    }

    #[tokio::test]
    async fn sse_body_at_8_mib_is_read_and_not_rejected_for_size() {
        let response = legacy_json_response(event_stream(vec![b'x'; EIGHT_MIB])).await;
        let status = response.status();
        let body = text(response).await;
        assert_ne!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");
        assert_eq!(body, "Missing MCP response");
    }
}
