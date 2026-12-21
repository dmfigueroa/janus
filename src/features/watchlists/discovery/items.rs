use super::{CursorBinding, DiscoveryError, Page, encode, invalid, positive_id, trimmed_text};
use crate::database::entities::watchlist_items;
use crate::features::watchlists::snapshot::{hydrate, order_token_from_ids};
use crate::features::watchlists::{ItemOrderMode, MediaType, WatchlistItem, WatchlistSummary, Watchlists, storage};
use sea_orm::{Condition, QuerySelect, TransactionTrait, prelude::*, sea_query::*};
use std::collections::BTreeMap;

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
    view: ResultView,
    page: Page,
}

pub enum FindQuery {
    Exact { selector: ExactSelector, watchlist_id: i64, view: ResultView },
    Text { query: String, watchlist_id: i64, view: ResultView, page: Page },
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

#[derive(Clone, Debug, PartialEq)]
pub enum ItemPage {
    Get {
        watchlist: Box<WatchlistSummary>,
        results: ItemResults,
        next_cursor: Option<String>,
        order_token: Option<String>,
    },
    Find {
        results: ItemResults,
        next_cursor: Option<String>,
    },
}

impl ItemPage {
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
    Items(Vec<WatchlistItem>),
    Titles(Vec<GroupedTitle>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupedTitle {
    pub source: String,
    pub provider_id: String,
    pub media_type: MediaType,
    pub title: String,
    pub matching_item_count: usize,
}

impl ItemQuery {
    pub fn validate_get(request: GetDiscoveryRequest) -> Result<Self, DiscoveryError> {
        Ok(Self::Get(GetQuery {
            view: ResultView::parse(request.result_view.as_deref())?,
            watchlist_id: positive_id(request.watchlist_id, "watchlistId")?
                .ok_or_else(|| invalid("Invalid watchlist ID."))?,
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
        let watchlist_id =
            positive_id(request.watchlist_id, "watchlistId")?.ok_or_else(|| invalid("Invalid watchlist ID."))?;
        let provider_identity = match (provider, provider_id, media_type) {
            (None, None, None) => None,
            (Some(provider), Some(provider_id), Some(media_type)) => {
                Some(ProviderIdentity { provider, provider_id, media_type })
            }
            _ => return Err(invalid("Provide one valid watchlist item selector.")),
        };
        let page_requested = request.page_size.is_some() || request.cursor.is_some();
        let find = match (item_id, provider_identity, query, page_requested) {
            (Some(item_id), None, None, false) => {
                FindQuery::Exact { watchlist_id, selector: ExactSelector::Id(item_id), view }
            }
            (None, Some(provider), None, false) => {
                FindQuery::Exact { watchlist_id, selector: ExactSelector::Provider(provider), view }
            }
            (None, None, Some(query), _) => {
                FindQuery::Text { watchlist_id, query, view, page: Page::new(request.page_size, request.cursor)? }
            }
            _ => return Err(invalid("Provide one valid watchlist item selector.")),
        };
        Ok(Self::Find(find))
    }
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
        let transaction = self.0.begin().await?;
        let (watchlist, mode) = match storage::watchlist(&transaction, query.watchlist_id).await? {
            Some(header) => {
                let mode = header.item_order_mode;
                let Some(wl) = hydrate(&transaction, vec![header], &[query.watchlist_id]).await?.into_iter().next()
                else {
                    return Err(invalid(format!("Watchlist {} was not found.", query.watchlist_id)));
                };
                (wl, mode)
            }
            None => return Err(invalid(format!("Watchlist {} was not found.", query.watchlist_id))),
        };
        let (results, has_more) =
            load_results_page(&transaction, query.watchlist_id, mode, "", query.view, offset, query.page.size())
                .await?;
        let order_token = if query.view == ResultView::Items {
            let ids: Vec<i64> = mode
                .apply_order(
                    watchlist_items::Entity::find()
                        .select_only()
                        .column(watchlist_items::Column::Id)
                        .filter(watchlist_items::Column::WatchlistId.eq(query.watchlist_id)),
                )
                .into_tuple()
                .all(&transaction)
                .await?;
            Some(order_token_from_ids(query.watchlist_id, mode, ids))
        } else {
            None
        };
        transaction.commit().await?;
        let next_cursor = has_more.then(|| encode(&binding, offset.saturating_add(query.page.size()))).transpose()?;
        Ok(ItemPage::Get { watchlist: Box::new(watchlist), results, next_cursor, order_token })
    }

    pub async fn find_page(&self, request: FindDiscoveryRequest) -> Result<ItemPage, DiscoveryError> {
        let ItemQuery::Find(query) = ItemQuery::validate_find(request)? else {
            return Err(invalid("Invalid discovery operation."));
        };
        match query {
            FindQuery::Exact { watchlist_id, selector, view } => {
                let selected = exact_items(&self.0, watchlist_id, &selector).await?;
                let results = match view {
                    ResultView::Items => ItemResults::Items(selected),
                    ResultView::Titles => ItemResults::Titles(grouped_titles(&selected)),
                };
                Ok(ItemPage::Find { results, next_cursor: None })
            }
            FindQuery::Text { watchlist_id, query, view, page } => {
                let binding = CursorBinding::Items {
                    watchlist_id,
                    page_size: page.size(),
                    query: Some(query.clone()),
                    titles: view == ResultView::Titles,
                };
                let offset = page.offset(&binding)?;
                let transaction = self.0.begin().await?;
                let Some(mode) = storage::item_order_mode(&transaction, watchlist_id).await? else {
                    return Err(invalid(format!("Watchlist {watchlist_id} was not found.")));
                };
                let (results, has_more) = load_results_page(
                    &transaction,
                    watchlist_id,
                    mode,
                    &query.to_ascii_lowercase(),
                    view,
                    offset,
                    page.size(),
                )
                .await?;
                transaction.commit().await?;
                let next_cursor = has_more.then(|| encode(&binding, offset.saturating_add(page.size()))).transpose()?;
                Ok(ItemPage::Find { results, next_cursor })
            }
        }
    }
}

fn grouped_titles(items: &[WatchlistItem]) -> Vec<GroupedTitle> {
    let mut grouped = BTreeMap::<(&str, &str, &str, &str), (MediaType, usize)>::new();
    for item in items {
        let (id, title) = item.group_title();
        grouped.entry((title, id, item.source.as_str(), item.media_type.as_str())).or_insert((item.media_type, 0)).1 +=
            1;
    }
    grouped
        .into_iter()
        .map(|((title, id, source, _), (media_type, matching_item_count))| GroupedTitle {
            source: source.to_owned(),
            provider_id: id.to_owned(),
            media_type,
            title: title.to_owned(),
            matching_item_count,
        })
        .collect()
}

async fn load_results_page<C: ConnectionTrait>(
    database: &C,

    watchlist_id: i64,

    mode: ItemOrderMode,

    normalized_query: &str,

    view: ResultView,

    offset: usize,

    page_size: usize,
) -> Result<(ItemResults, bool), DiscoveryError> {
    let page_vec = |len: usize, truncate: &mut dyn FnMut(usize)| {
        let has_more = len > page_size;
        truncate(page_size);
        has_more
    };
    let limit = page_size + 1;
    match view {
        ResultView::Items => {
            let mut rows = storage::apply_text_filter(watchlist_id, mode, normalized_query)
                .offset(offset as u64)
                .limit(limit as u64)
                .all(database)
                .await?;
            let has_more = page_vec(rows.len(), &mut |n| rows.truncate(n));
            Ok((ItemResults::Items(rows), has_more))
        }
        ResultView::Titles => {
            let mut titles = grouped_titles_page(database, watchlist_id, normalized_query, offset, limit).await?;
            let has_more = page_vec(titles.len(), &mut |n| titles.truncate(n));
            Ok((ItemResults::Titles(titles), has_more))
        }
    }
}

async fn exact_items<C: ConnectionTrait>(
    database: &C,

    watchlist_id: i64,

    selector: &ExactSelector,
) -> Result<Vec<WatchlistItem>, DbErr> {
    match selector {
        ExactSelector::Id(target_id) => {
            Ok(storage::item_in_watchlist(database, watchlist_id, *target_id).await?.into_iter().collect())
        }
        ExactSelector::Provider(provider) => {
            let Some(mode) = storage::item_order_mode(database, watchlist_id).await? else {
                return Ok(Vec::new());
            };
            let id_match = Condition::any()
                .add(watchlist_items::Column::TmdbId.eq(provider.provider_id.as_str()))
                .add(watchlist_items::Column::ParentId.eq(provider.provider_id.as_str()));
            mode.apply_order(
                watchlist_items::Entity::find()
                    .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
                    .filter(watchlist_items::Column::Source.eq(provider.provider.as_str()))
                    .filter(watchlist_items::Column::MediaType.eq(provider.media_type))
                    .filter(id_match),
            )
            .all(database)
            .await
        }
    }
}

async fn grouped_titles_page<C: ConnectionTrait>(
    database: &C,

    watchlist_id: i64,

    normalized_query: &str,

    offset: usize,

    limit: usize,
) -> Result<Vec<GroupedTitle>, DbErr> {
    use watchlist_items::Column;
    let mut select = Query::select();
    select
        .expr_as(Func::coalesce([Expr::col(Column::ParentTitle), Expr::col(Column::Title)]), Alias::new("group_title"))
        .expr_as(Func::coalesce([Expr::col(Column::ParentId), Expr::col(Column::TmdbId)]), Alias::new("group_id"))
        .column(Column::Source)
        .column(Column::MediaType)
        .expr_as(Func::count(Expr::col(Asterisk)), Alias::new("match_count"))
        .from(watchlist_items::Entity)
        .and_where(Expr::col(Column::WatchlistId).eq(watchlist_id));
    if !normalized_query.is_empty() {
        select.and_where(storage::text_match_expr(normalized_query));
    }
    select
        .group_by_col(Alias::new("group_title"))
        .group_by_col(Alias::new("group_id"))
        .group_by_col(Column::Source)
        .group_by_col(Column::MediaType)
        .order_by(Alias::new("group_title"), Order::Asc)
        .order_by(Alias::new("group_id"), Order::Asc)
        .order_by(Column::Source, Order::Asc)
        .order_by(Column::MediaType, Order::Asc)
        .offset(offset as u64)
        .limit(limit as u64);
    database
        .query_all(&select)
        .await?
        .into_iter()
        .map(|row| {
            Ok(GroupedTitle {
                title: row.try_get_by_index(0)?,
                provider_id: row.try_get_by_index(1)?,
                source: row.try_get_by_index(2)?,
                media_type: row.try_get_by_index(3)?,
                matching_item_count: row.try_get_by_index::<i64>(4)? as usize,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::watchlists::test_item;

    #[test]
    fn grouped_titles_sort_media_types_by_stored_spelling() {
        let make = |media_type| WatchlistItem {
            tmdb_id: "shared".into(),
            media_type,
            title: "Same".into(),
            ..test_item(1, false, None)
        };
        let titles = grouped_titles(&[make(MediaType::Movie), make(MediaType::Anime)]);
        assert_eq!(
            titles.iter().map(|title| title.media_type).collect::<Vec<_>>(),
            vec![MediaType::Anime, MediaType::Movie]
        );
    }
}
