use serde::Serialize;
use serde_json::{Number, Value};

/// Created watchlist payload returned by `create_watchlists`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedWatchlist {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    pub item_order_mode: &'static str,
}

/// One ordered batch-tool outcome. Serialized with camelCase optional identity fields.
#[derive(Debug)]
pub struct BatchEntry {
    success: bool,
    code: &'static str,
    message: String,
    watchlist_id: Option<Number>,
    watchlist_item_id: Option<i64>,
    moved_item_id: Option<i64>,
    reference_item_id: Option<i64>,
    watchlist: Option<CreatedWatchlist>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BatchResultRow {
    index: usize,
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

    pub fn with_watchlist_id(mut self, watchlist_id: impl Into<Number>) -> Self {
        self.watchlist_id = Some(watchlist_id.into());
        self
    }

    pub fn with_watchlist_item_id(mut self, watchlist_item_id: i64) -> Self {
        self.watchlist_item_id = Some(watchlist_item_id);
        self
    }

    pub fn with_moved_item_id(mut self, moved_item_id: i64) -> Self {
        self.moved_item_id = Some(moved_item_id);
        self
    }

    pub fn with_reference_item_id(mut self, reference_item_id: i64) -> Self {
        self.reference_item_id = Some(reference_item_id);
        self
    }

    pub fn with_watchlist(mut self, watchlist: CreatedWatchlist) -> Self {
        self.watchlist = Some(watchlist);
        self
    }

    fn into_row(self, index: usize) -> BatchResultRow {
        BatchResultRow {
            index,
            success: self.success,
            code: self.code,
            message: self.message,
            watchlist_id: self.watchlist_id,
            watchlist_item_id: self.watchlist_item_id,
            moved_item_id: self.moved_item_id,
            reference_item_id: self.reference_item_id,
            watchlist: self.watchlist,
        }
    }
}

pub fn render(entries: Vec<BatchEntry>) -> Value {
    let response = BatchResponse {
        results: entries
            .into_iter()
            .enumerate()
            .map(|(index, entry)| entry.into_row(index))
            .collect(),
    };
    // BatchResultRow only holds JSON-safe scalars and CreatedWatchlist.
    serde_json::to_value(response).expect("batch response serializes")
}

pub fn internal_error() -> BatchEntry {
    BatchEntry::failed(
        "internal_error",
        "The operation failed unexpectedly. Verify its state before retrying.",
    )
}
