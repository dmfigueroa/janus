use super::addition::{InsertionIntent, InsertionPosition};
use super::storage::{bump_revision, immediate};
use super::{FieldPatch, ItemOrderMode, Watchlists};
use crate::{
    integrations::{Providers, provider::BoxFuture},
    sync::InvalidationHub,
};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use rmcp::{ErrorData, RoleServer, ServerHandler, model::*, service::RequestContext};
use sea_orm::{DatabaseTransaction, TransactionTrait};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::{collections::HashSet, sync::Arc};

pub mod batched;
pub mod lineups;
pub mod media;
mod mutations;

pub use lineups::paged;

const INTERNAL_ERROR_MESSAGE: &str = "The operation failed unexpectedly. Verify its state before retrying.";
const MCP_SSE_BODY_LIMIT: usize = 8 * 1024 * 1024;

#[derive(Clone)]
pub struct WatchlistMcp {
    lists: Watchlists,
    providers: Providers,
    sync: InvalidationHub,
}

impl WatchlistMcp {
    pub(crate) fn new(lists: Watchlists, providers: Providers, sync: InvalidationHub) -> Self {
        Self { lists, providers, sync }
    }
}

enum Route {
    Paged(&'static paged::Contract),
    Lineups(&'static lineups::Contract),
    Batched(&'static batched::Contract),
    Media(media::MediaTool, &'static Tool),
    Mutation(mutations::Op, &'static Tool),
}

impl Route {
    fn tool(&self) -> &'static Tool {
        match self {
            Self::Paged(contract) => &contract.tool,
            Self::Lineups(contract) => &contract.tool,
            Self::Batched(contract) => &contract.tool,
            Self::Media(_, tool) | Self::Mutation(_, tool) => tool,
        }
    }
}

fn routes() -> impl Iterator<Item = Route> {
    paged::contracts()
        .iter()
        .map(Route::Paged)
        .chain(lineups::contracts().iter().map(Route::Lineups))
        .chain(media::tools().iter().map(|(op, tool)| Route::Media(*op, tool)))
        .chain(batched::contracts().iter().map(Route::Batched))
        .chain(mutations::tools().iter().map(|(op, tool)| Route::Mutation(*op, tool)))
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
        Ok(ListToolsResult { tools: routes().map(|route| route.tool().clone()).collect(), ..Default::default() })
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
        let args = request.arguments.unwrap_or_default();
        let called = match route {
            Route::Paged(contract) => paged::call(&self.lists, contract, args).await,
            Route::Lineups(contract) => lineups::call(&self.lists, contract, args).await,
            Route::Batched(contract) => batched::call(&self.lists, contract, args).await,
            Route::Media(media::MediaTool::Search, _) => media::call_search(&self.providers, args).await,
            Route::Media(media::MediaTool::Add, _) => media::call_add(&self.lists, &self.providers, args).await,
            Route::Media(media::MediaTool::AddCustom, _) => media::call_add_custom(&self.lists, args).await,
            Route::Mutation(op, _) => mutations::call(&self.lists, op, args).await,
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
            Err(msg) => CallToolResult::error(vec![ContentBlock::text(msg)]),
        };
        response.result_type = None;
        Ok(response.into())
    }
}

/// Preserve v1's externally visible legacy transport responses around the SDK.
pub async fn compatibility(request: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    let mcp = request.uri().path() == "/mcp";
    let (deleting, posting) =
        (request.method() == axum::http::Method::DELETE, request.method() == axum::http::Method::POST);
    let mut response = next.run(request).await;
    if mcp && deleting && response.status() == StatusCode::ACCEPTED {
        *response.status_mut() = StatusCode::OK;
    }
    if mcp && response.status() == StatusCode::NOT_FOUND {
        return (StatusCode::NOT_FOUND, "MCP session not found").into_response();
    }
    if mcp && posting && response.headers().get(header::CONTENT_TYPE).is_some_and(|value| value == "text/event-stream")
    {
        return legacy_json_response(response).await;
    }
    response
}

pub async fn legacy_json_response(response: axum::response::Response) -> axum::response::Response {
    let (mut parts, body) = response.into_parts();
    let bytes = match axum::body::to_bytes(body, MCP_SSE_BODY_LIMIT).await {
        Ok(bytes) => bytes,
        Err(error)
            if std::iter::successors(std::error::Error::source(&error), |cause| cause.source())
                .any(|cause| cause.is::<http_body_util::LengthLimitError>()) =>
        {
            return (StatusCode::PAYLOAD_TOO_LARGE, "MCP response exceeds 8 MiB").into_response();
        }
        Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, "Unable to read MCP response").into_response(),
    };
    let Some(message) = String::from_utf8_lossy(&bytes)
        .lines()
        .filter_map(|line| line.strip_prefix("data: ").and_then(|data| serde_json::from_str::<Value>(data).ok()))
        .find(|message| {
            message.get("id").is_some() && (message.get("result").is_some() || message.get("error").is_some())
        })
    else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "Missing MCP response").into_response();
    };
    parts.headers.insert(header::CONTENT_TYPE, header::HeaderValue::from_static("application/json"));
    for key in [header::CONTENT_LENGTH, header::CACHE_CONTROL, header::CONNECTION] {
        parts.headers.remove(key);
    }
    axum::response::Response::from_parts(parts, axum::body::Body::from(message.to_string()))
}

macro_rules! contract_registry {
    ($op_field:ident : $op_ty:ty) => {
        pub struct Contract {
            pub name: &'static str,
            pub tool: Tool,
            pub accepted: &'static [&'static str],
            $op_field: $op_ty,
        }
        static CONTRACTS: std::sync::LazyLock<Vec<Contract>> = std::sync::LazyLock::new(build_contracts);
        pub fn contract(name: &str) -> Option<&'static Contract> {
            CONTRACTS.iter().find(|contract| contract.name == name)
        }
        pub fn contracts() -> &'static [Contract] {
            &CONTRACTS
        }
    };
}

use contract_registry;

macro_rules! json_schemas {
    ($($name:ident => $body:tt),+ $(,)?) => { $(fn $name() -> Value { json!($body) })+ };
}

json_schemas!(

    s => {"type": "string"},

    ns => {"type": ["string", "null"]},

    n => {"type": "number"},

    nn => {"type": ["number", "null"]},

    b => {"type": "boolean"},

    int => {"type": "integer"},

    pos => {"type": "integer", "minimum": 1},

);

fn arr(items: Value) -> Value {
    json!({"type": "array", "items": items})
}

fn enm(values: &[&str]) -> Value {
    json!({"type": "string", "enum": values})
}

fn desc(mut schema: Value, text: &str) -> Value {
    schema["description"] = json!(text);
    schema
}

fn obj(properties: Value, required: Option<Value>) -> Map<String, Value> {
    let mut schema = Map::from_iter([("type".into(), "object".into()), ("properties".into(), properties)]);
    if let Some(required) = required {
        schema.insert("required".into(), required);
    }
    schema
}

fn req_obj(properties: Value) -> Value {
    let required: Vec<Value> =
        properties.as_object().map(|map| map.keys().cloned().map(Value::String).collect()).unwrap_or_default();
    Value::Object(obj(properties, Some(Value::Array(required))))
}

fn output(properties: Value, required: Option<Value>) -> Arc<Map<String, Value>> {
    Arc::new(obj(properties, required))
}

fn batch_in(key: &str, items: Value) -> Map<String, Value> {
    let mut props = Map::new();
    props.insert(key.into(), json!({"type": "array", "minItems": 1, "items": items}));
    obj(Value::Object(props), Some(json!([key])))
}

fn batch_out(extra: &[(&str, Value)]) -> Arc<Map<String, Value>> {
    let mut props = Map::from_iter([
        ("index".into(), json!({"type": "integer", "minimum": 0})),
        ("success".into(), b()),
        ("code".into(), s()),
        ("message".into(), s()),
    ]);
    for (key, value) in extra {
        props.insert((*key).into(), value.clone());
    }
    output(
        json!({"results": arr(json!({"type": "object", "properties": props, "required": ["index", "success", "code", "message"]}))}),
        Some(json!(["results"])),
    )
}

fn ann(read_only: bool, destructive: bool, idempotent: Option<bool>) -> ToolAnnotations {
    let base = ToolAnnotations::new().read_only(read_only).destructive(destructive);
    idempotent.map_or(base.clone(), |value| base.idempotent(value))
}

fn build_tool(
    name: &'static str,

    title: &'static str,

    description: &'static str,

    input: Map<String, Value>,

    out: Arc<Map<String, Value>>,

    annotations: ToolAnnotations,
) -> Tool {
    Tool::new(name, description, input).with_title(title).with_annotations(annotations).with_raw_output_schema(out)
}

fn batch_row(index: usize, success: bool, code: &str, message: impl Serialize) -> Value {
    json!({"index": index, "success": success, "code": code, "message": message})
}

fn internal_row(index: usize) -> Value {
    batch_row(index, false, "internal_error", INTERNAL_ERROR_MESSAGE)
}

async fn run_transactional_batch<Item, Outcome, F>(
    lists: &Watchlists,

    label: &str,

    items: Vec<Result<Item, Outcome>>,

    mut execute: F,

    mut make_internal_error: impl FnMut(usize) -> Outcome,

    mut on_commit_failure: impl FnMut(usize, &mut Outcome),
) -> Vec<Outcome>
where
    F: for<'a> FnMut(&'a DatabaseTransaction, usize, Item, &'a mut HashSet<i64>) -> BoxFuture<'a, Outcome>,
{
    let fallback = |entries: Vec<Result<Item, Outcome>>, error_fn: &mut dyn FnMut(usize) -> Outcome| {
        entries.into_iter().enumerate().map(|(index, entry)| entry.err().unwrap_or_else(|| error_fn(index))).collect()
    };
    if !items.iter().any(Result::is_ok) {
        return fallback(items, &mut make_internal_error);
    }
    let transaction = match lists.0.begin_with_options(immediate()).await {
        Ok(transaction) => transaction,
        Err(error) => {
            eprintln!("MCP {label} transaction begin failed: {error}");
            return fallback(items, &mut make_internal_error);
        }
    };
    let (mut touched, mut results) = (HashSet::new(), Vec::with_capacity(items.len()));
    for (index, item) in items.into_iter().enumerate() {
        results.push(match item {
            Err(rejected) => rejected,
            Ok(command) => execute(&transaction, index, command, &mut touched).await,
        });
    }
    for watchlist_id in touched {
        if let Err(error) = bump_revision(&transaction, watchlist_id).await {
            eprintln!("MCP {label} revision bump failed for watchlist {watchlist_id}: {error}");
        }
    }
    if let Err(error) = transaction.commit().await {
        eprintln!("MCP {label} commit failed: {error}");
        for (index, outcome) in results.iter_mut().enumerate() {
            on_commit_failure(index, outcome);
        }
    }
    results
}

struct ShapeError;

#[derive(Clone, Copy)]
enum PresentInteger {
    Absent,
    Value(i64),
    NotInteger,
}

impl PresentInteger {
    fn required(self) -> Result<i64, &'static str> {
        match self {
            Self::Value(id) => Ok(id),
            Self::Absent => Err("Required"),
            Self::NotInteger => Err("Expected integer, received number"),
        }
    }
}

fn json_integer(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| {
        let num = value.as_f64()?;
        (num.is_finite() && num.fract() == 0.0 && num >= i64::MIN as f64 && num < i64::MAX as f64).then_some(num as i64)
    })
}

fn positive_integer(value: &Value) -> Option<i64> {
    json_integer(value).filter(|number| *number > 0)
}

fn expected(kind: &str, value: &Value) -> String {
    let actual = match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    };
    format!("Expected {kind}, received {actual}")
}

fn zod_positive_int(value: &Value) -> Result<i64, String> {
    let Some(integer) = json_integer(value) else {
        return Err(if value.is_number() {
            "Expected integer, received float".into()
        } else {
            expected("number", value)
        });
    };
    if integer <= 0 { Err("Number must be greater than 0".into()) } else { Ok(integer) }
}

fn non_empty_array<'a>(
    arguments: &'a Map<String, Value>,

    key: &str,

    message: impl Into<String>,
) -> Result<&'a [Value], String> {
    arguments
        .get(key)
        .and_then(Value::as_array)
        .filter(|entries| !entries.is_empty())
        .map(Vec::as_slice)
        .ok_or_else(|| message.into())
}

fn parse_insertion(
    entry: &Map<String, Value>,

    position_key: &str,

    allow_null: bool,

    invalid_message: &str,

    zod_reference: bool,
) -> Result<Option<InsertionIntent>, String> {
    let reference = match entry.get("referenceItemId") {
        None => None,
        Some(Value::Null) if allow_null => None,
        Some(value) if zod_reference => Some(zod_positive_int(value)?),
        Some(value) => Some(value.as_i64().filter(|id| *id > 0).ok_or_else(|| invalid_message.to_owned())?),
    };
    let position = match entry.get(position_key) {
        None => None,
        Some(Value::Null) if allow_null => None,
        Some(Value::String(value)) => Some(InsertionPosition::parse(value).ok_or_else(|| invalid_message.to_owned())?),
        Some(_) => return Err(invalid_message.to_owned()),
    };
    match (position.is_some_and(InsertionPosition::is_anchor), reference) {
        (true, None) => Err(format!("referenceItemId is required when {position_key} is before or after.")),
        (false, Some(_)) => Err(format!("referenceItemId may only be set when {position_key} is before or after.")),
        _ => InsertionIntent::from_parts(position, reference).map_err(str::to_owned),
    }
}

fn present<'a, T>(
    object: &'a Map<String, Value>,

    key: &str,

    parse: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<Option<T>, ShapeError> {
    match object.get(key) {
        None => Ok(None),
        Some(value) => parse(value).map(Some).ok_or(ShapeError),
    }
}

fn field_patch<'a, T>(
    object: &'a Map<String, Value>,

    key: &str,

    parse: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<FieldPatch<T>, ShapeError> {
    match object.get(key) {
        None => Ok(FieldPatch::Keep),
        Some(Value::Null) => Ok(FieldPatch::Clear),
        Some(value) => parse(value).map(FieldPatch::Replace).ok_or(ShapeError),
    }
}

fn present_integer(object: &Map<String, Value>, key: &str) -> Result<PresentInteger, ShapeError> {
    match object.get(key) {
        None => Ok(PresentInteger::Absent),
        Some(Value::Number(number)) => Ok(number.as_i64().map_or(PresentInteger::NotInteger, PresentInteger::Value)),
        Some(_) => Err(ShapeError),
    }
}

fn item_order_mode(object: &Map<String, Value>) -> Result<Option<ItemOrderMode>, ShapeError> {
    present(object, "itemOrderMode", |value| value.as_str().and_then(ItemOrderMode::parse))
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
            assert_eq!(crate::sync::scopes_for_tool(tool.name.as_ref()).is_some(), !read_only, "{}", tool.name);
        }
    }
}
