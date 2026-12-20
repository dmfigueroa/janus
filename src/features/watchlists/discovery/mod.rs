mod items;
mod sql;

pub use items::{
    ExactSelector, FindDiscoveryRequest, FindQuery, GetDiscoveryRequest, GetQuery, ItemQuery,
    ProviderIdentity,
};
pub use sql::{GroupedTitle, ItemPage, ItemResults};

pub(crate) use items::media_type_strings;

use crate::features::watchlists::{WatchlistRecord, WatchlistSummary, Watchlists};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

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

#[derive(Clone, Debug, PartialEq)]
pub struct SummaryPage {
    pub watchlists: Vec<WatchlistSummary>,
    pub next_cursor: Option<String>,
}

#[derive(Debug)]
pub enum DiscoveryError {
    InvalidInput(String),
    Database(sea_orm::DbErr),
}
impl From<String> for DiscoveryError {
    fn from(m: String) -> Self {
        Self::InvalidInput(m)
    }
}
impl From<sea_orm::DbErr> for DiscoveryError {
    fn from(e: sea_orm::DbErr) -> Self {
        Self::Database(e)
    }
}
impl std::error::Error for DiscoveryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Database(e) => Some(e),
            Self::InvalidInput(_) => None,
        }
    }
}
impl std::fmt::Display for DiscoveryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidInput(m) => f.write_str(m),
            Self::Database(e) => write!(f, "{e}"),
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
            .map(|s| {
                usize::try_from(s)
                    .ok()
                    .filter(|s| (1..=Self::MAX_SIZE).contains(s))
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
        self.cursor
            .as_deref()
            .map_or(Ok(0), |c| cursor_offset(c, binding))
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
                let mut v = json!({"orderBy": order_by, "order": order});
                if let Some(s) = search {
                    v["searchQuery"] = json!(s);
                }
                v
            }
            Self::Items {
                watchlist_id,
                page_size,
                query,
                titles,
            } => {
                let mut v = json!({"watchlistId": watchlist_id, "pageSize": page_size});
                if let Some(q) = query {
                    v["query"] = json!(q);
                }
                if *titles {
                    v["resultView"] = json!("titles");
                }
                v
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
        .and_then(|o| usize::try_from(o).ok())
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
        .map(|t| {
            let t = t.trim().to_owned();
            if t.is_empty() {
                Err(invalid(format!("Invalid {key}.")))
            } else {
                Ok(t)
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

pub(crate) fn folded(value: &str) -> String {
    value.nfc().collect::<String>().to_lowercase()
}

impl Watchlists {
    pub async fn summaries(
        &self,
        operation: DiscoveryOperation,
        request: SummaryDiscoveryRequest,
    ) -> Result<SummaryPage, DiscoveryError> {
        if !operation.is_summary() {
            return Err(invalid("Invalid discovery operation."));
        }
        let order_by: &'static str = match request.order_by.as_deref().unwrap_or("createdAt") {
            "createdAt" => "createdAt",
            "lastWatched" => "lastWatched",
            "lastAdded" => "lastAdded",
            _ => return Err(invalid("Invalid orderBy.")),
        };
        let order: &'static str = match request.order.as_deref().unwrap_or("desc") {
            "asc" => "asc",
            "desc" => "desc",
            _ => return Err(invalid("Invalid order.")),
        };
        let page = Page::new(request.page_size, request.cursor)?;
        let query = trimmed_text(request.query, "query")?;
        let search = if operation == DiscoveryOperation::Search {
            Some(folded(
                query
                    .as_deref()
                    .ok_or_else(|| invalid("A search query is required."))?,
            ))
        } else {
            None
        };
        let binding = CursorBinding::Summaries {
            order_by,
            order,
            search: search.clone(),
        };
        let (offset, page_size) = (page.offset(&binding)?, page.size());
        let (watchlists, eligible_count) = self
            .summaries_for(|headers| {
                let mut eligible: Vec<_> = headers
                    .iter()
                    .filter(|l| search.as_ref().is_none_or(|n| folded(&l.name).contains(n)))
                    .collect();
                eligible.sort_by(|l, r| {
                    let cmp = sort_key(l, order_by)
                        .cmp(&sort_key(r, order_by))
                        .then_with(|| l.id.cmp(&r.id));
                    if order == "desc" { cmp.reverse() } else { cmp }
                });
                (
                    eligible
                        .iter()
                        .skip(offset)
                        .take(page_size)
                        .map(|l| l.id)
                        .collect(),
                    eligible.len(),
                )
            })
            .await?;
        let next_cursor = (eligible_count.saturating_sub(offset) > page_size)
            .then(|| encode(&binding, offset.saturating_add(page_size)))
            .transpose()?;
        Ok(SummaryPage {
            watchlists,
            next_cursor,
        })
    }
}

fn sort_key<'a>(l: &'a WatchlistRecord, order_by: &str) -> Option<&'a str> {
    match order_by {
        "lastWatched" => l.last_watched_at.as_deref(),
        "lastAdded" => Some(l.last_item_added_at.as_deref().unwrap_or(&l.created_at)),
        _ => Some(l.created_at.as_str()),
    }
}

#[cfg(test)]
mod tests;
