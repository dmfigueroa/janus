mod items;

use crate::features::watchlists::{WatchlistRecord, WatchlistSummary, Watchlists};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
pub(crate) use items::media_type_strings;
pub use items::{
    ExactSelector, FindDiscoveryRequest, FindQuery, GetDiscoveryRequest, GetQuery, GroupedTitle, ItemPage, ItemQuery,
    ItemResults, ProviderIdentity,
};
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
    const DEFAULT_SIZE: usize = 50;
    const MAX_SIZE: usize = 100;

    pub(super) fn new(page_size: Option<i64>, cursor: Option<String>) -> Result<Self, DiscoveryError> {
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
        self.cursor.as_deref().map_or(Ok(0), |cursor| cursor_offset(cursor, binding))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CursorBinding {
    Summaries { order_by: &'static str, order: &'static str, search: Option<String> },
    Items { watchlist_id: i64, page_size: usize, query: Option<String>, titles: bool },
}

impl CursorBinding {
    fn value(&self) -> Value {
        match self {
            Self::Summaries { order_by, order, search } => {
                let mut value = json!({"orderBy": order_by, "order": order});
                if let Some(search) = search {
                    value["searchQuery"] = json!(search);
                }
                value
            }
            Self::Items { watchlist_id, page_size, query, titles } => {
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
    let decoded = URL_SAFE_NO_PAD.decode(cursor).map_err(|_| invalid("Invalid cursor."))?;
    let mut cursor: Value = serde_json::from_slice(&decoded).map_err(|_| invalid("Invalid cursor."))?;
    let offset = cursor
        .get("offset")
        .and_then(Value::as_u64)
        .and_then(|offset| usize::try_from(offset).ok())
        .ok_or_else(|| invalid("Invalid cursor."))?;
    cursor.as_object_mut().ok_or_else(|| invalid("Invalid cursor."))?.remove("offset");
    if cursor != binding.value() {
        return Err(invalid("Invalid cursor."));
    }
    Ok(offset)
}

pub(super) fn encode(binding: &CursorBinding, offset: usize) -> Result<String, DiscoveryError> {
    let mut cursor = binding.value();
    cursor["offset"] = json!(offset);
    Ok(URL_SAFE_NO_PAD.encode(serde_json::to_vec(&cursor).map_err(|_| invalid("Invalid cursor."))?))
}

pub(super) fn invalid(message: impl Into<String>) -> DiscoveryError {
    DiscoveryError::InvalidInput(message.into())
}

pub(super) fn trimmed_text(value: Option<String>, key: &str) -> Result<Option<String>, DiscoveryError> {
    value
        .map(|text| {
            let trimmed = text.trim().to_owned();
            if trimmed.is_empty() { Err(invalid(format!("Invalid {key}."))) } else { Ok(trimmed) }
        })
        .transpose()
}

pub(super) fn positive_id(value: Option<i64>, key: &str) -> Result<Option<i64>, DiscoveryError> {
    value.map(|id| if id > 0 { Ok(id) } else { Err(invalid(format!("Invalid {key}."))) }).transpose()
}

pub(crate) fn folded(value: &str) -> String {
    if value.is_ascii() { value.to_ascii_lowercase() } else { value.nfc().collect::<String>().to_lowercase() }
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
            Some(folded(query.as_deref().ok_or_else(|| invalid("A search query is required."))?))
        } else {
            None
        };
        let binding = CursorBinding::Summaries { order_by, order, search: search.clone() };
        let (offset, page_size) = (page.offset(&binding)?, page.size());
        let (watchlists, eligible_count) = self
            .summaries_for(|headers| {
                let mut eligible: Vec<_> = headers
                    .iter()
                    .filter(|list| search.as_ref().is_none_or(|needle| folded(&list.name).contains(needle)))
                    .collect();
                eligible.sort_by(|left, right| {
                    let cmp =
                        sort_key(left, order_by).cmp(&sort_key(right, order_by)).then_with(|| left.id.cmp(&right.id));
                    if order == "desc" { cmp.reverse() } else { cmp }
                });
                (eligible.iter().skip(offset).take(page_size).map(|list| list.id).collect(), eligible.len())
            })
            .await?;
        let next_cursor = (eligible_count.saturating_sub(offset) > page_size)
            .then(|| encode(&binding, offset.saturating_add(page_size)))
            .transpose()?;
        Ok(SummaryPage { watchlists, next_cursor })
    }
}

fn sort_key<'a>(watchlist: &'a WatchlistRecord, order_by: &str) -> Option<&'a str> {
    match order_by {
        "lastWatched" => watchlist.last_watched_at.as_deref(),
        "lastAdded" => Some(watchlist.last_item_added_at.as_deref().unwrap_or(&watchlist.created_at)),
        _ => Some(watchlist.created_at.as_str()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn binding_strategy() -> impl Strategy<Value = CursorBinding> {
        let summary = (
            prop::sample::select(vec!["createdAt", "lastWatched", "lastAdded"]),
            prop::sample::select(vec!["asc", "desc"]),
            prop::option::of("[a-z0-9 ]{1,12}"),
        )
            .prop_map(|(order_by, order, search)| CursorBinding::Summaries { order_by, order, search });
        let items = (1_i64..10_000, 1_usize..=Page::MAX_SIZE, prop::option::of("[a-z0-9 ]{1,12}"), any::<bool>())
            .prop_map(|(watchlist_id, page_size, query, titles)| CursorBinding::Items {
                watchlist_id,
                page_size,
                query,
                titles,
            });
        prop_oneof![summary, items]
    }

    #[test]
    fn discovery_validation_and_folding() {
        assert_eq!(Page::new(None, None).unwrap().size(), Page::DEFAULT_SIZE);
        assert_eq!(Page::new(Some(1), None).unwrap().size(), 1);
        assert_eq!(Page::new(Some(Page::MAX_SIZE as i64), None).unwrap().size(), Page::MAX_SIZE);
        assert!(
            Page::new(Some(0), None).is_err()
                && Page::new(Some(-5), None).is_err()
                && Page::new(Some(Page::MAX_SIZE as i64 + 1), None).is_err()
        );
        assert_eq!(folded("Cafe\u{0301}"), folded("CAFÉ"));
        assert_eq!(folded("ΟΣ"), folded("ος"));
        assert_eq!(trimmed_text(None, "query").unwrap(), None);
        assert_eq!(trimmed_text(Some("  hello  ".into()), "query").unwrap(), Some("hello".into()));
        assert!(trimmed_text(Some("   ".into()), "query").is_err());
        assert_eq!(positive_id(Some(42), "watchlistId").unwrap(), Some(42));
        assert!(positive_id(Some(0), "watchlistId").is_err() && positive_id(Some(-1), "watchlistId").is_err());
    }

    proptest! {
        #[test]
        fn cursor_round_trips_offset_for_matching_binding(binding in binding_strategy(), offset in 0_usize..100_000) {
            let encoded = encode(&binding, offset).unwrap();
            prop_assert_eq!(Page::new(None, Some(encoded)).unwrap().offset(&binding).unwrap(), offset);
        }
        #[test]
        fn cursor_rejects_any_distinct_binding(left in binding_strategy(), right in binding_strategy(), offset in 0_usize..10_000) {
            prop_assume!(left != right);
            let encoded = encode(&left, offset).unwrap();
            prop_assert!(Page::new(None, Some(encoded)).unwrap().offset(&right).is_err());
        }
        #[test]
        fn arbitrary_garbage_cursors_are_rejected(garbage in "[^\\x00]{1,64}", binding in binding_strategy()) {
            prop_assert!(Page::new(None, Some(garbage)).unwrap().offset(&binding).is_err());
        }
    }
}
