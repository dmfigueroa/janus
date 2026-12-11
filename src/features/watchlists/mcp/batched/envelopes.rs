use serde::Serialize;
use serde_json::{Number, Value};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedWatchlist {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    pub item_order_mode: &'static str,
}

#[derive(Debug, Serialize)]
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
    watchlist: Option<CreatedWatchlist>,
}

#[derive(Serialize)]
struct BatchResultRow {
    index: usize,
    #[serde(flatten)]
    entry: BatchEntry,
}

#[derive(Serialize)]
struct BatchResponse {
    results: Vec<BatchResultRow>,
}

impl BatchEntry {
    fn blank(success: bool, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            success,
            code,
            message: message.into(),
            watchlist_id: None,
            watchlist_item_id: None,
            moved_item_id: None,
            reference_item_id: None,
            watchlist: None,
        }
    }

    pub fn done(code: &'static str, message: impl Into<String>) -> Self {
        Self::blank(true, code, message)
    }

    pub fn failed(code: &'static str, message: impl Into<String>) -> Self {
        Self::blank(false, code, message)
    }

    pub fn with_watchlist_id(self, watchlist_id: impl Into<Option<i64>>) -> Self {
        self.with_raw_watchlist_id(watchlist_id.into().map(Number::from))
    }

    pub(in crate::features::watchlists::mcp) fn with_raw_watchlist_id(
        mut self,
        watchlist_id: Option<Number>,
    ) -> Self {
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
        self.watchlist = Some(watchlist);
        self
    }
}

pub fn render(entries: Vec<BatchEntry>) -> Value {
    let results = entries
        .into_iter()
        .enumerate()
        .map(|(index, entry)| BatchResultRow { index, entry })
        .collect();
    serde_json::to_value(BatchResponse { results }).expect("batch response serializes")
}

pub fn internal_error() -> BatchEntry {
    BatchEntry::failed(
        "internal_error",
        "The operation failed unexpectedly. Verify its state before retrying.",
    )
}
