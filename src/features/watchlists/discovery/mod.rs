//! Watchlist discovery: typed summary and item reads with private cursors.

mod items;
mod sql;
mod summary;

pub use items::{
    ExactSelector, FindDiscoveryRequest, FindQuery, GetDiscoveryRequest, GetQuery, ItemQuery,
    ProviderIdentity,
};
pub use sql::{GroupedTitle, ItemPage, ItemResults};
pub use summary::SummaryPage;

pub(crate) use items::media_type_strings;
pub(crate) use summary::folded;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscoveryOperation {
    List,
    Search,
    Get,
    Find,
}

impl DiscoveryOperation {
    pub fn is_summary(self) -> bool {
        matches!(self, Self::List | Self::Search)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SummaryDiscoveryRequest {
    pub query: Option<String>,
    pub order_by: Option<String>,
    pub order: Option<String>,
    pub page_size: Option<i64>,
    pub cursor: Option<String>,
}

#[derive(Debug)]
pub enum DiscoveryError {
    InvalidInput(String),
    Database(sea_orm::DbErr),
}

impl From<String> for DiscoveryError {
    fn from(message: String) -> Self {
        Self::InvalidInput(message)
    }
}
impl From<sea_orm::DbErr> for DiscoveryError {
    fn from(error: sea_orm::DbErr) -> Self {
        Self::Database(error)
    }
}

impl std::error::Error for DiscoveryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Database(error) => Some(error),
            Self::InvalidInput(_) => None,
        }
    }
}

impl std::fmt::Display for DiscoveryError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidInput(message) => formatter.write_str(message),
            Self::Database(error) => write!(formatter, "{error}"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Page {
    size: usize,
    cursor: Option<String>,
}

impl Page {
    pub(super) const DEFAULT_SIZE: usize = 50;
    pub(super) const MAX_SIZE: usize = 100;

    pub(super) fn new(
        page_size: Option<i64>,
        cursor: Option<String>,
    ) -> Result<Self, DiscoveryError> {
        let size = page_size
            .map(|size| {
                usize::try_from(size)
                    .ok()
                    .filter(|size| (1..=Self::MAX_SIZE).contains(size))
                    .ok_or_else(|| invalid("Invalid pageSize."))
            })
            .transpose()?
            .unwrap_or(Self::DEFAULT_SIZE);
        Ok(Self { size, cursor })
    }

    pub(super) fn size(&self) -> usize {
        self.size
    }

    pub(super) fn offset(&self, binding: &CursorBinding) -> Result<usize, DiscoveryError> {
        match &self.cursor {
            Some(cursor) => cursor_offset(cursor, binding),
            None => Ok(0),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CursorBinding {
    Summaries {
        order_by: &'static str,
        order: &'static str,
        search: Option<String>,
    },
    Items {
        watchlist_id: i64,
        page_size: usize,
        query: Option<String>,
        titles: bool,
    },
}

impl CursorBinding {
    fn value(&self) -> Value {
        match self {
            Self::Summaries {
                order_by,
                order,
                search,
            } => {
                let mut value = json!({"orderBy": order_by, "order": order});
                if let Some(search) = search {
                    value["searchQuery"] = json!(search);
                }
                value
            }
            Self::Items {
                watchlist_id,
                page_size,
                query,
                titles,
            } => {
                let mut value = json!({"watchlistId": watchlist_id, "pageSize": page_size});
                if let Some(query) = query {
                    value["query"] = json!(query);
                }
                if *titles {
                    value["resultView"] = json!("titles");
                }
                value
            }
        }
    }
}

fn cursor_offset(cursor: &str, binding: &CursorBinding) -> Result<usize, DiscoveryError> {
    let decoded = URL_SAFE_NO_PAD
        .decode(cursor)
        .map_err(|_| invalid("Invalid cursor."))?;
    let mut cursor: Value =
        serde_json::from_slice(&decoded).map_err(|_| invalid("Invalid cursor."))?;
    let offset = cursor
        .get("offset")
        .and_then(Value::as_u64)
        .and_then(|offset| usize::try_from(offset).ok())
        .ok_or_else(|| invalid("Invalid cursor."))?;
    cursor
        .as_object_mut()
        .ok_or_else(|| invalid("Invalid cursor."))?
        .remove("offset");
    if cursor != binding.value() {
        return Err(invalid("Invalid cursor."));
    }
    Ok(offset)
}

pub(super) fn encode(binding: &CursorBinding, offset: usize) -> Result<String, DiscoveryError> {
    let mut cursor = binding.value();
    cursor["offset"] = json!(offset);
    let bytes = serde_json::to_vec(&cursor).map_err(|_| invalid("Invalid cursor."))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

#[cfg(test)]
use encode as encode_cursor;

pub(super) fn invalid(message: impl Into<String>) -> DiscoveryError {
    DiscoveryError::InvalidInput(message.into())
}

pub(super) fn trimmed_text(
    value: Option<String>,
    key: &str,
) -> Result<Option<String>, DiscoveryError> {
    value
        .map(|text| {
            let text = text.trim().to_owned();
            if text.is_empty() {
                Err(invalid(format!("Invalid {key}.")))
            } else {
                Ok(text)
            }
        })
        .transpose()
}

pub(super) fn positive_id(value: Option<i64>, key: &str) -> Result<Option<i64>, DiscoveryError> {
    value
        .map(|id| {
            if id > 0 {
                Ok(id)
            } else {
                Err(invalid(format!("Invalid {key}.")))
            }
        })
        .transpose()
}

#[cfg(test)]
mod tests;
