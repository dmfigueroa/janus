//! Item discovery: selectors, grouped titles, ordering and item pagination.
//!
//! A get reads one watchlist and pages it. A find selects items by item ID,
//! provider identity or free text. Those are separate operations, so each has
//! its own validated query type and its own read path. Selector precedence is
//! unchanged: an item ID, then a provider identity, then free text. A
//! watchlist item's grouped title is its parent identity and title when
//! present, otherwise its own.

mod query;

pub use query::{
    ExactSelector, FindDiscoveryRequest, FindQuery, GetDiscoveryRequest, GetQuery, ItemQuery,
    ProviderIdentity,
};

use super::{CursorBinding, DiscoveryError, invalid, paginate};
use crate::features::watchlists::{
    MediaType, WatchlistDetail, WatchlistItem, WatchlistSnapshot, WatchlistSummary, Watchlists,
};
use query::ResultView;
use std::collections::BTreeMap;

/// One page of discovered items or titles, ready for an adapter.
#[derive(Clone, Debug, PartialEq)]
pub enum ItemPage {
    /// Whole-watchlist read with summary and optional reorder token.
    Get {
        watchlist: Box<WatchlistSummary>,
        results: ItemResults,
        next_cursor: Option<String>,
        order_token: Option<String>,
    },
    /// Selector read without a watchlist summary envelope.
    Find {
        results: ItemResults,
        next_cursor: Option<String>,
    },
}

impl ItemPage {
    fn empty_find(view: ResultView) -> Self {
        Self::Find {
            results: match view {
                ResultView::Items => ItemResults::Items(Vec::new()),
                ResultView::Titles => ItemResults::Titles(Vec::new()),
            },
            next_cursor: None,
        }
    }

    pub fn results(&self) -> &ItemResults {
        match self {
            Self::Get { results, .. } | Self::Find { results, .. } => results,
        }
    }

    pub fn next_cursor(&self) -> Option<&String> {
        match self {
            Self::Get { next_cursor, .. } | Self::Find { next_cursor, .. } => next_cursor.as_ref(),
        }
    }

    pub fn watchlist(&self) -> Option<&WatchlistSummary> {
        match self {
            Self::Get { watchlist, .. } => Some(watchlist.as_ref()),
            Self::Find { .. } => None,
        }
    }

    pub fn order_token(&self) -> Option<&String> {
        match self {
            Self::Get { order_token, .. } => order_token.as_ref(),
            Self::Find { .. } => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ItemResults {
    /// Stored items in discovery order.
    Items(Vec<WatchlistItem>),
    /// Distinct title identities with their matching item counts.
    Titles(Vec<GroupedTitle>),
}

/// A distinct title selected from a watchlist, with its matching item count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupedTitle {
    pub source: String,
    pub provider_id: String,
    pub media_type: MediaType,
    pub title: String,
    pub matching_item_count: usize,
}

pub(crate) fn media_type_strings() -> [&'static str; 7] {
    MediaType::all_as_str()
}

impl Watchlists {
    /// Typed get-watchlist discovery for callers that own their protocol projection.
    ///
    /// # Errors
    ///
    /// Returns [`DiscoveryError`] for invalid input, a missing watchlist or a
    /// failed database read.
    pub async fn get_page(&self, request: GetDiscoveryRequest) -> Result<ItemPage, DiscoveryError> {
        match ItemQuery::validate_get(request)? {
            ItemQuery::Get(query) => self.get_items(query).await,
            ItemQuery::Find(_) => Err(invalid("Invalid discovery operation.")),
        }
    }

    /// Typed find-items discovery for callers that own their protocol projection.
    ///
    /// # Errors
    ///
    /// Returns [`DiscoveryError`] for invalid input, a missing watchlist or a
    /// failed database read.
    pub async fn find_page(
        &self,
        request: FindDiscoveryRequest,
    ) -> Result<ItemPage, DiscoveryError> {
        match ItemQuery::validate_find(request)? {
            ItemQuery::Find(query) => self.find_items(query).await,
            ItemQuery::Get(_) => Err(invalid("Invalid discovery operation.")),
        }
    }

    async fn get_items(&self, query: GetQuery) -> Result<ItemPage, DiscoveryError> {
        let watchlist_id = query.watchlist_id;
        let (watchlist, items, order_token) = match query.view {
            ResultView::Items => {
                let Some(WatchlistDetail {
                    watchlist,
                    items,
                    order_token,
                }) = self
                    .detail(watchlist_id)
                    .await
                    .map_err(DiscoveryError::Database)?
                else {
                    return Err(watchlist_not_found(watchlist_id));
                };
                (watchlist, items, Some(order_token))
            }
            ResultView::Titles => {
                let Some(WatchlistSnapshot { watchlist, items }) = self
                    .snapshot(watchlist_id)
                    .await
                    .map_err(DiscoveryError::Database)?
                else {
                    return Err(watchlist_not_found(watchlist_id));
                };
                (watchlist, items, None)
            }
        };
        let binding = CursorBinding::Items {
            watchlist_id,
            page_size: query.page.size(),
            query: None,
            titles: query.view == ResultView::Titles,
        };
        let (results, next_cursor) = match query.view {
            ResultView::Items => {
                let (items, cursor) = paginate(items, &query.page, &binding)?;
                (ItemResults::Items(items), cursor)
            }
            ResultView::Titles => {
                let grouped = grouped_titles(&items);
                let (titles, cursor) = paginate(grouped, &query.page, &binding)?;
                (ItemResults::Titles(titles), cursor)
            }
        };
        Ok(ItemPage::Get {
            watchlist: Box::new(watchlist),
            results,
            next_cursor,
            order_token,
        })
    }

    async fn find_items(&self, query: FindQuery) -> Result<ItemPage, DiscoveryError> {
        match query {
            FindQuery::Exact {
                watchlist_id,
                selector,
                view,
            } => {
                let Some(WatchlistSnapshot { items, .. }) = self
                    .snapshot(watchlist_id)
                    .await
                    .map_err(DiscoveryError::Database)?
                else {
                    return Ok(ItemPage::empty_find(view));
                };
                let selected = select_exact(items, selector);
                let results = match view {
                    ResultView::Items => ItemResults::Items(selected),
                    ResultView::Titles => ItemResults::Titles(grouped_titles(&selected)),
                };
                Ok(ItemPage::Find {
                    results,
                    next_cursor: None,
                })
            }
            FindQuery::Text {
                watchlist_id,
                query,
                view,
                page,
            } => {
                let Some(WatchlistSnapshot { items, .. }) = self
                    .snapshot(watchlist_id)
                    .await
                    .map_err(DiscoveryError::Database)?
                else {
                    return Err(watchlist_not_found(watchlist_id));
                };
                let selected = filter_text(items, &query);
                let binding = CursorBinding::Items {
                    watchlist_id,
                    page_size: page.size(),
                    query: Some(query),
                    titles: view == ResultView::Titles,
                };
                let (results, next_cursor) = match view {
                    ResultView::Items => {
                        let (items, cursor) = paginate(selected, &page, &binding)?;
                        (ItemResults::Items(items), cursor)
                    }
                    ResultView::Titles => {
                        let grouped = grouped_titles(&selected);
                        let (titles, cursor) = paginate(grouped, &page, &binding)?;
                        (ItemResults::Titles(titles), cursor)
                    }
                };
                Ok(ItemPage::Find {
                    results,
                    next_cursor,
                })
            }
        }
    }
}

fn watchlist_not_found(watchlist_id: i64) -> DiscoveryError {
    invalid(format!("Watchlist {watchlist_id} was not found."))
}

fn select_exact(items: Vec<WatchlistItem>, selector: ExactSelector) -> Vec<WatchlistItem> {
    match selector {
        ExactSelector::Id(target) => items.into_iter().filter(|item| item.id == target).collect(),
        ExactSelector::Provider(provider) => items
            .into_iter()
            .filter(|item| {
                item.source == provider.provider
                    && (item.tmdb_id == provider.provider_id
                        || item.parent_id.as_deref() == Some(provider.provider_id.as_str()))
                    && item.media_type == provider.media_type
            })
            .collect(),
    }
}

fn filter_text(items: Vec<WatchlistItem>, query: &str) -> Vec<WatchlistItem> {
    let query = query.to_ascii_lowercase();
    items
        .into_iter()
        .filter(|item| item.matches_text(&query))
        .collect()
}

fn grouped_titles(items: &[WatchlistItem]) -> Vec<GroupedTitle> {
    // Title, provider id and source borrow from `items`. Groups sort by the
    // stored media type spelling.
    let grouped = items.iter().fold(
        BTreeMap::<(&str, &str, &str, &str), (MediaType, usize)>::new(),
        |mut grouped, item| {
            let (id, title) = item.group_title();
            let entry = grouped
                .entry((title, id, item.source.as_str(), item.media_type.as_str()))
                .or_insert((item.media_type, 0));
            entry.1 += 1;
            grouped
        },
    );
    grouped
        .into_iter()
        .map(
            |((title, id, source, _), (media_type, matching_item_count))| GroupedTitle {
                source: source.to_owned(),
                provider_id: id.to_owned(),
                media_type,
                title: title.to_owned(),
                matching_item_count,
            },
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored_item(media_type: MediaType) -> WatchlistItem {
        WatchlistItem {
            id: 1,
            watchlist_id: 41,
            tmdb_id: "shared".into(),
            source: "tmdb".into(),
            media_type,
            title: "Same".into(),
            parent_id: None,
            parent_title: None,
            season: None,
            episode: None,
            poster_path: None,
            release_date: None,
            vote_average: None,
            runtime: None,
            custom_rank: None,
            is_watched: false,
            authors: None,
            added_at: "2020-01-01 00:00:00".into(),
        }
    }

    #[test]
    fn grouped_titles_sort_media_types_by_stored_spelling() {
        let titles =
            grouped_titles(&[stored_item(MediaType::Movie), stored_item(MediaType::Anime)]);
        assert_eq!(
            titles
                .iter()
                .map(|title| title.media_type)
                .collect::<Vec<_>>(),
            vec![MediaType::Anime, MediaType::Movie]
        );
    }
}
