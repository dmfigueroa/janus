use crate::database::entities::watchlist_items;
use crate::features::watchlists::snapshot::{hydrate, order_token_from_ids};
use crate::features::watchlists::storage;
use crate::features::watchlists::{ItemOrderMode, MediaType, WatchlistItem, WatchlistSummary};
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DbErr, EntityTrait, Order, QueryFilter, QuerySelect,
    sea_query::{Alias, Asterisk, Expr, ExprTrait, Func, Query},
};

use super::DiscoveryError;
use super::items::{ExactSelector, ResultView};
use std::collections::BTreeMap;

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

pub(super) fn grouped_titles(items: &[WatchlistItem]) -> Vec<GroupedTitle> {
    let mut grouped = BTreeMap::<(&str, &str, &str, &str), (MediaType, usize)>::new();
    for item in items {
        let (id, title) = item.group_title();
        grouped
            .entry((title, id, item.source.as_str(), item.media_type.as_str()))
            .or_insert((item.media_type, 0))
            .1 += 1;
    }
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

pub(super) async fn load_results_page<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    mode: ItemOrderMode,
    normalized_query: &str,
    view: ResultView,
    offset: usize,
    page_size: usize,
) -> Result<(ItemResults, bool), DiscoveryError> {
    let limit = page_size + 1;
    match view {
        ResultView::Items => {
            let mut rows = storage::apply_text_filter(watchlist_id, mode, normalized_query)
                .offset(offset as u64)
                .limit(limit as u64)
                .all(database)
                .await
                .map_err(DiscoveryError::Database)?;
            let has_more = rows.len() > page_size;
            rows.truncate(page_size);
            Ok((ItemResults::Items(rows), has_more))
        }
        ResultView::Titles => {
            let mut titles =
                grouped_titles_page(database, watchlist_id, normalized_query, offset, limit)
                    .await
                    .map_err(DiscoveryError::Database)?;
            let has_more = titles.len() > page_size;
            titles.truncate(page_size);
            Ok((ItemResults::Titles(titles), has_more))
        }
    }
}

pub(super) async fn load_summary<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
) -> Result<Option<WatchlistSummary>, DbErr> {
    let Some(header) = storage::watchlist(database, watchlist_id).await? else {
        return Ok(None);
    };
    Ok(hydrate(database, vec![header], &[watchlist_id])
        .await?
        .into_iter()
        .next())
}

pub(super) async fn order_token_for_watchlist<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    mode: ItemOrderMode,
) -> Result<String, DbErr> {
    let ids: Vec<i64> = mode
        .apply_order(
            watchlist_items::Entity::find()
                .select_only()
                .column(watchlist_items::Column::Id)
                .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id)),
        )
        .into_tuple()
        .all(database)
        .await?;
    Ok(order_token_from_ids(watchlist_id, mode, ids))
}

pub(super) async fn exact_items<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    selector: &ExactSelector,
) -> Result<Vec<WatchlistItem>, DbErr> {
    match selector {
        ExactSelector::Id(target_id) => {
            Ok(
                storage::item_in_watchlist(database, watchlist_id, *target_id)
                    .await?
                    .into_iter()
                    .collect(),
            )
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
        .expr_as(
            Func::coalesce([Expr::col(Column::ParentTitle), Expr::col(Column::Title)]),
            Alias::new("group_title"),
        )
        .expr_as(
            Func::coalesce([Expr::col(Column::ParentId), Expr::col(Column::TmdbId)]),
            Alias::new("group_id"),
        )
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

    #[test]
    fn grouped_titles_sort_media_types_by_stored_spelling() {
        let make = |media_type| WatchlistItem {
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
        };
        let titles = grouped_titles(&[make(MediaType::Movie), make(MediaType::Anime)]);
        assert_eq!(
            titles
                .iter()
                .map(|title| title.media_type)
                .collect::<Vec<_>>(),
            vec![MediaType::Anime, MediaType::Movie]
        );
    }
}
