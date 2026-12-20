use super::{
    CursorBinding, DiscoveryError, Page, encode, invalid, positive_id,
    sql::{self, ItemPage, ItemResults, grouped_titles},
    trimmed_text,
};
use crate::features::watchlists::{MediaType, Watchlists, storage};
use sea_orm::TransactionTrait;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GetDiscoveryRequest {
    pub watchlist_id: Option<i64>,
    pub page_size: Option<i64>,
    pub cursor: Option<String>,
    pub result_view: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FindDiscoveryRequest {
    pub watchlist_id: Option<i64>,
    pub watchlist_item_id: Option<i64>,
    pub provider: Option<String>,
    pub provider_id: Option<String>,
    pub media_type: Option<String>,
    pub query: Option<String>,
    pub page_size: Option<i64>,
    pub cursor: Option<String>,
    pub result_view: Option<String>,
}

pub enum ItemQuery {
    Get(GetQuery),
    Find(FindQuery),
}

pub struct GetQuery {
    pub watchlist_id: i64,
    pub(super) view: ResultView,
    pub(super) page: Page,
}

pub enum FindQuery {
    Exact {
        selector: ExactSelector,
        watchlist_id: i64,
        view: ResultView,
    },
    Text {
        query: String,
        watchlist_id: i64,
        view: ResultView,
        page: Page,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExactSelector {
    Id(i64),
    Provider(ProviderIdentity),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderIdentity {
    pub provider: String,
    pub provider_id: String,
    pub media_type: MediaType,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultView {
    Items,
    Titles,
}

impl ResultView {
    fn parse(value: Option<&str>) -> Result<Self, DiscoveryError> {
        match value.unwrap_or("items") {
            "items" => Ok(Self::Items),
            "titles" => Ok(Self::Titles),
            _ => Err(invalid("Invalid resultView.")),
        }
    }
}

impl ItemQuery {
    pub fn validate_get(request: GetDiscoveryRequest) -> Result<Self, DiscoveryError> {
        Ok(Self::Get(GetQuery {
            view: ResultView::parse(request.result_view.as_deref())?,
            watchlist_id: required_watchlist_id(request.watchlist_id)?,
            page: Page::new(request.page_size, request.cursor)?,
        }))
    }

    pub fn validate_find(request: FindDiscoveryRequest) -> Result<Self, DiscoveryError> {
        let view = ResultView::parse(request.result_view.as_deref())?;
        let media_type = request
            .media_type
            .map(|raw| MediaType::parse(&raw).ok_or_else(|| invalid("Invalid mediaType.")))
            .transpose()?;
        let query = trimmed_text(request.query, "query")?;
        let provider = trimmed_text(request.provider, "provider")?;
        let provider_id = trimmed_text(request.provider_id, "providerId")?;
        let item_id = positive_id(request.watchlist_item_id, "watchlistItemId")?;
        let watchlist_id = required_watchlist_id(request.watchlist_id)?;
        let provider_identity = match (provider, provider_id, media_type) {
            (None, None, None) => None,
            (Some(provider), Some(provider_id), Some(media_type)) => Some(ProviderIdentity {
                provider,
                provider_id,
                media_type,
            }),
            _ => return Err(invalid("Provide one valid watchlist item selector.")),
        };
        let page_requested = request.page_size.is_some() || request.cursor.is_some();
        let find = match (item_id, provider_identity, query, page_requested) {
            (Some(item_id), None, None, false) => FindQuery::Exact {
                watchlist_id,
                selector: ExactSelector::Id(item_id),
                view,
            },
            (None, Some(provider), None, false) => FindQuery::Exact {
                watchlist_id,
                selector: ExactSelector::Provider(provider),
                view,
            },
            (None, None, Some(query), _) => FindQuery::Text {
                watchlist_id,
                query,
                view,
                page: Page::new(request.page_size, request.cursor)?,
            },
            _ => return Err(invalid("Provide one valid watchlist item selector.")),
        };
        Ok(Self::Find(find))
    }
}

fn required_watchlist_id(watchlist_id: Option<i64>) -> Result<i64, DiscoveryError> {
    positive_id(watchlist_id, "watchlistId")?.ok_or_else(|| invalid("Invalid watchlist ID."))
}

pub(crate) fn media_type_strings() -> [&'static str; 7] {
    MediaType::all_as_str()
}

impl Watchlists {
    pub async fn get_page(&self, request: GetDiscoveryRequest) -> Result<ItemPage, DiscoveryError> {
        let ItemQuery::Get(query) = ItemQuery::validate_get(request)? else {
            return Err(invalid("Invalid discovery operation."));
        };
        let binding = CursorBinding::Items {
            watchlist_id: query.watchlist_id,
            page_size: query.page.size(),
            query: None,
            titles: query.view == ResultView::Titles,
        };
        let offset = query.page.offset(&binding)?;
        let transaction = self.0.begin().await.map_err(DiscoveryError::Database)?;
        let Some(watchlist) = sql::load_summary(&transaction, query.watchlist_id)
            .await
            .map_err(DiscoveryError::Database)?
        else {
            return Err(invalid(format!(
                "Watchlist {} was not found.",
                query.watchlist_id
            )));
        };
        let mode = watchlist.watchlist.item_order_mode;
        let (results, has_more) = sql::load_results_page(
            &transaction,
            query.watchlist_id,
            mode,
            "",
            query.view,
            offset,
            query.page.size(),
        )
        .await?;
        let order_token = if query.view == ResultView::Items {
            Some(
                sql::order_token_for_watchlist(&transaction, query.watchlist_id, mode)
                    .await
                    .map_err(DiscoveryError::Database)?,
            )
        } else {
            None
        };
        transaction
            .commit()
            .await
            .map_err(DiscoveryError::Database)?;
        let next_cursor = has_more
            .then(|| encode(&binding, offset.saturating_add(query.page.size())))
            .transpose()?;
        Ok(ItemPage::Get {
            watchlist: Box::new(watchlist),
            results,
            next_cursor,
            order_token,
        })
    }

    pub async fn find_page(
        &self,
        request: FindDiscoveryRequest,
    ) -> Result<ItemPage, DiscoveryError> {
        let ItemQuery::Find(query) = ItemQuery::validate_find(request)? else {
            return Err(invalid("Invalid discovery operation."));
        };
        match query {
            FindQuery::Exact {
                watchlist_id,
                selector,
                view,
            } => {
                let selected = sql::exact_items(&self.0, watchlist_id, &selector)
                    .await
                    .map_err(DiscoveryError::Database)?;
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
                let binding = CursorBinding::Items {
                    watchlist_id,
                    page_size: page.size(),
                    query: Some(query.clone()),
                    titles: view == ResultView::Titles,
                };
                let offset = page.offset(&binding)?;
                let transaction = self.0.begin().await.map_err(DiscoveryError::Database)?;
                let Some(mode) = storage::item_order_mode(&transaction, watchlist_id)
                    .await
                    .map_err(DiscoveryError::Database)?
                else {
                    return Err(invalid(format!("Watchlist {watchlist_id} was not found.")));
                };
                let (results, has_more) = sql::load_results_page(
                    &transaction,
                    watchlist_id,
                    mode,
                    &query.to_ascii_lowercase(),
                    view,
                    offset,
                    page.size(),
                )
                .await?;
                transaction
                    .commit()
                    .await
                    .map_err(DiscoveryError::Database)?;
                let next_cursor = has_more
                    .then(|| encode(&binding, offset.saturating_add(page.size())))
                    .transpose()?;
                Ok(ItemPage::Find {
                    results,
                    next_cursor,
                })
            }
        }
    }
}
