mod parse;
mod run;
mod schema;

use super::McpCallError;
use super::batch::{BatchEnvelope, INTERNAL_ERROR_MESSAGE, IndexedResult};
use super::parse::non_empty_array;
use crate::features::watchlists::Watchlists;
use parse::{BatchTool, parse_entries};
use rmcp::model::Tool;
use serde::Serialize;
use serde_json::{Map, Number, Value};
use std::sync::LazyLock;

pub struct Contract {
    pub name: &'static str,
    pub tool: Tool,
    pub accepted: &'static [&'static str],
    kind: BatchTool,
}

static CONTRACTS: LazyLock<Vec<Contract>> = LazyLock::new(schema::build_contracts);

pub fn contract(name: &str) -> Option<&'static Contract> {
    CONTRACTS.iter().find(|contract| contract.name == name)
}

pub fn contracts() -> &'static [Contract] {
    &CONTRACTS
}

pub(super) async fn call(
    lists: &Watchlists,
    contract: &Contract,
    mut arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    arguments.retain(|key, _| contract.accepted.contains(&key.as_str()));
    let (key, empty_message) = contract.kind.entries();
    let entries = non_empty_array(&arguments, key, empty_message)?;
    let attempts = parse_entries(contract.kind, entries)?;
    Ok(run::run_batch(lists, attempts).await)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedWatchlist {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    pub item_order_mode: &'static str,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchEntry {
    success: bool,
    code: &'static str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    watchlist_id: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    watchlist_item_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    moved_item_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reference_item_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    watchlist: Option<Box<CreatedWatchlist>>,
}

impl BatchEntry {
    pub fn done(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            success: true,
            code,
            message: message.into(),
            ..Self::default()
        }
    }

    pub fn failed(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            success: false,
            code,
            message: message.into(),
            ..Self::default()
        }
    }

    pub fn is_success(&self) -> bool {
        self.success
    }

    pub fn with_watchlist_id(self, watchlist_id: impl Into<Option<i64>>) -> Self {
        self.with_raw_watchlist_id(watchlist_id.into().map(Number::from))
    }

    pub(super) fn with_raw_watchlist_id(mut self, watchlist_id: Option<Number>) -> Self {
        self.watchlist_id = watchlist_id;
        self
    }

    pub fn with_watchlist_item_id(mut self, watchlist_item_id: impl Into<Option<i64>>) -> Self {
        self.watchlist_item_id = watchlist_item_id.into();
        self
    }

    pub fn with_moved_item_id(mut self, moved_item_id: impl Into<Option<i64>>) -> Self {
        self.moved_item_id = moved_item_id.into();
        self
    }

    pub fn with_reference_item_id(mut self, reference_item_id: impl Into<Option<i64>>) -> Self {
        self.reference_item_id = reference_item_id.into();
        self
    }

    pub fn with_watchlist(mut self, watchlist: CreatedWatchlist) -> Self {
        self.watchlist = Some(Box::new(watchlist));
        self
    }
}

pub fn render(entries: Vec<BatchEntry>) -> Value {
    let results = entries
        .into_iter()
        .enumerate()
        .map(|(index, outcome)| IndexedResult { index, outcome })
        .collect();
    serde_json::to_value(BatchEnvelope { results }).expect("batch response serializes")
}

pub fn internal_error() -> BatchEntry {
    BatchEntry::failed("internal_error", INTERNAL_ERROR_MESSAGE)
}
