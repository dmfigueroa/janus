use super::{
    CursorBinding, DiscoveryError, DiscoveryOperation, Page, SummaryDiscoveryRequest, encode,
    invalid, trimmed_text,
};
use crate::features::watchlists::{WatchlistRecord, WatchlistSummary, Watchlists};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug, PartialEq)]
pub struct SummaryPage {
    pub watchlists: Vec<WatchlistSummary>,
    pub next_cursor: Option<String>,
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
        let order_by = match request.order_by.as_deref().unwrap_or("createdAt") {
            "createdAt" => "createdAt",
            "lastWatched" => "lastWatched",
            "lastAdded" => "lastAdded",
            _ => return Err(invalid("Invalid orderBy.")),
        };
        let order = match request.order.as_deref().unwrap_or("desc") {
            "asc" => "asc",
            "desc" => "desc",
            _ => return Err(invalid("Invalid order.")),
        };
        let page = Page::new(request.page_size, request.cursor)?;
        let query = trimmed_text(request.query, "query")?;
        let search = if operation == DiscoveryOperation::Search {
            let text = query
                .as_deref()
                .ok_or_else(|| invalid("A search query is required."))?;
            Some(folded(text))
        } else {
            None
        };
        let binding = CursorBinding::Summaries {
            order_by,
            order,
            search: search.clone(),
        };
        let offset = page.offset(&binding)?;
        let page_size = page.size();
        let (watchlists, eligible_count) = self
            .summaries_for(|headers| {
                let mut eligible: Vec<_> = headers
                    .iter()
                    .filter(|list| {
                        search
                            .as_ref()
                            .is_none_or(|needle| folded(&list.name).contains(needle))
                    })
                    .collect();
                eligible.sort_by(|left, right| {
                    let compared = sort_key(left, order_by)
                        .cmp(&sort_key(right, order_by))
                        .then_with(|| left.id.cmp(&right.id));
                    if order == "desc" {
                        compared.reverse()
                    } else {
                        compared
                    }
                });
                let ids = eligible
                    .iter()
                    .skip(offset)
                    .take(page_size)
                    .map(|list| list.id)
                    .collect();
                (ids, eligible.len())
            })
            .await
            .map_err(DiscoveryError::Database)?;
        let next_cursor = (eligible_count.saturating_sub(offset) > page_size)
            .then(|| encode(&binding, offset.saturating_add(page_size)))
            .transpose()?;
        Ok(SummaryPage {
            watchlists,
            next_cursor,
        })
    }
}

fn sort_key<'a>(list: &'a WatchlistRecord, order_by: &str) -> Option<&'a str> {
    match order_by {
        "lastWatched" => list.last_watched_at.as_deref(),
        "lastAdded" => Some(
            list.last_item_added_at
                .as_deref()
                .unwrap_or(&list.created_at),
        ),
        _ => Some(list.created_at.as_str()),
    }
}

pub(crate) fn folded(value: &str) -> String {
    value.nfc().collect::<String>().to_lowercase()
}
