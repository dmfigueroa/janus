//! MCP page contracts: tools whose results are paginated envelopes.

mod envelopes;
mod schema;

pub(super) use envelopes::summary_json;
pub use envelopes::{item_envelope, summary_envelope};
pub(super) use schema::summary_schema;

use super::McpCallError;
use crate::features::watchlists::{
    Watchlists,
    discovery::{
        DiscoveryError, DiscoveryOperation, FindDiscoveryRequest, GetDiscoveryRequest,
        SummaryDiscoveryRequest,
    },
};
use rmcp::model::Tool;
use serde_json::{Map, Value};
use std::sync::LazyLock;

pub struct Contract {
    pub name: &'static str,
    pub tool: Tool,
    pub accepted: &'static [&'static str],
    pub(super) operation: DiscoveryOperation,
}

static CONTRACTS: LazyLock<Vec<Contract>> = LazyLock::new(schema::build_contracts);

/// Declarations for every page-shaped tool, in protocol listing order.
pub(super) fn tools() -> Vec<Tool> {
    CONTRACTS
        .iter()
        .map(|contract| contract.tool.clone())
        .collect()
}

pub(super) fn tool(name: &str) -> Option<Tool> {
    contract(name).map(|contract| contract.tool.clone())
}

pub fn contract(name: &str) -> Option<&'static Contract> {
    CONTRACTS.iter().find(|contract| contract.name == name)
}

pub fn contracts() -> &'static [Contract] {
    &CONTRACTS
}

pub(super) async fn call(
    lists: &Watchlists,
    contract: &Contract,
    arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    let operation = contract.operation;
    let arguments = normalize(contract, arguments);
    let discovered = match operation {
        DiscoveryOperation::List | DiscoveryOperation::Search => {
            let request =
                summary_request_from_arguments(&arguments).map_err(McpCallError::Failure)?;
            lists
                .summaries(operation, request)
                .await
                .map(summary_envelope)
        }
        DiscoveryOperation::Get => {
            let request = get_request_from_arguments(&arguments).map_err(McpCallError::Failure)?;
            lists.get_page(request).await.map(item_envelope)
        }
        DiscoveryOperation::Find => {
            let request = find_request_from_arguments(&arguments).map_err(McpCallError::Failure)?;
            lists.find_page(request).await.map(item_envelope)
        }
    };
    discovered.map_err(|error| McpCallError::Failure(message_for(operation, error)))
}

fn message_for(operation: DiscoveryOperation, error: DiscoveryError) -> String {
    match error {
        DiscoveryError::InvalidInput(message) => message,
        DiscoveryError::Database(error) => {
            eprintln!("MCP discovery database error: {error}");
            if operation.is_summary() {
                "Unable to load watchlists.".into()
            } else {
                "Unable to load watchlist.".into()
            }
        }
    }
}

/// Only `get_watchlist` coerces its selector: v1's Zod schema used JavaScript
/// `Number` there. Other selectors and page sizes accept JSON numbers only.
fn normalize(contract: &Contract, arguments: Map<String, Value>) -> Map<String, Value> {
    let mut arguments = arguments;
    arguments.retain(|key, _| contract.accepted.contains(&key.as_str()));
    if contract.name == "get_watchlist"
        && let Some(value) = arguments.get_mut("watchlistId")
        && let Some(number) = coerced_number(value, false).and_then(serde_json::Number::from_f64)
    {
        *value = Value::Number(number);
    }
    arguments
}

fn coerced_number(value: &Value, in_array: bool) -> Option<f64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .map(|number| number as f64)
            .or_else(|| number.as_f64()),
        Value::Bool(true) if !in_array => Some(1.0),
        Value::String(text) => {
            let text = text.trim();
            let radix = if text.starts_with("0x") || text.starts_with("0X") {
                Some(16)
            } else if text.starts_with("0b") || text.starts_with("0B") {
                Some(2)
            } else if text.starts_with("0o") || text.starts_with("0O") {
                Some(8)
            } else {
                None
            };
            if let Some(radix) = radix {
                u64::from_str_radix(&text[2..], radix)
                    .ok()
                    .map(|number| number as f64)
            } else {
                text.parse().ok()
            }
        }
        Value::Array(values) if values.len() == 1 => coerced_number(&values[0], true),
        _ => None,
    }
}

fn positive_json_integer(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| {
                number.as_f64().and_then(|number| {
                    (number.is_finite()
                        && number.fract() == 0.0
                        && number > 0.0
                        && number < i64::MAX as f64)
                        .then_some(number as i64)
                })
            })
            .filter(|number| *number > 0),
        _ => None,
    }
}

fn argument_text(arguments: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    arguments
        .get(key)
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("Invalid {key}."))
        })
        .transpose()
}

fn argument_number(arguments: &Map<String, Value>, key: &str) -> Result<Option<i64>, String> {
    arguments
        .get(key)
        .map(|value| positive_json_integer(value).ok_or_else(|| format!("Invalid {key}.")))
        .transpose()
}

fn summary_request_from_arguments(
    arguments: &Map<String, Value>,
) -> Result<SummaryDiscoveryRequest, String> {
    Ok(SummaryDiscoveryRequest {
        query: argument_text(arguments, "query")?,
        order_by: argument_text(arguments, "orderBy")?,
        order: argument_text(arguments, "order")?,
        page_size: argument_number(arguments, "pageSize")?,
        cursor: argument_text(arguments, "cursor")?,
    })
}

fn get_request_from_arguments(
    arguments: &Map<String, Value>,
) -> Result<GetDiscoveryRequest, String> {
    Ok(GetDiscoveryRequest {
        watchlist_id: argument_number(arguments, "watchlistId")?,
        page_size: argument_number(arguments, "pageSize")?,
        cursor: argument_text(arguments, "cursor")?,
        result_view: argument_text(arguments, "resultView")?,
    })
}

fn find_request_from_arguments(
    arguments: &Map<String, Value>,
) -> Result<FindDiscoveryRequest, String> {
    Ok(FindDiscoveryRequest {
        watchlist_id: argument_number(arguments, "watchlistId")?,
        watchlist_item_id: argument_number(arguments, "watchlistItemId")?,
        provider: argument_text(arguments, "provider")?,
        provider_id: argument_text(arguments, "providerId")?,
        media_type: argument_text(arguments, "mediaType")?,
        query: argument_text(arguments, "query")?,
        page_size: argument_number(arguments, "pageSize")?,
        cursor: argument_text(arguments, "cursor")?,
        result_view: argument_text(arguments, "resultView")?,
    })
}
