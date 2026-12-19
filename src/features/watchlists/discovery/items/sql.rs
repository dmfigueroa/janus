use crate::database::entities::watchlist_items;
use crate::features::watchlists::snapshot::hydrate;
use crate::features::watchlists::storage;
use crate::features::watchlists::{ItemOrderMode, MediaType, WatchlistItem, WatchlistSummary};
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DbErr, EntityTrait, Order, QueryFilter, QuerySelect,
    sea_query::{Alias, Asterisk, Expr, ExprTrait, Func, Query},
};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;

use super::query::ResultView;
use super::{DiscoveryError, ExactSelector, GroupedTitle, ItemResults};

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
            let mut rows = items_page(
                database,
                watchlist_id,
                mode,
                normalized_query,
                offset,
                limit,
            )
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
    let summaries = hydrate(database, vec![header], &[watchlist_id]).await?;
    Ok(summaries.into_iter().next())
}

pub(super) async fn items_page<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    mode: ItemOrderMode,
    normalized_query: &str,
    offset: usize,
    limit: usize,
) -> Result<Vec<WatchlistItem>, DbErr> {
    storage::apply_text_filter(watchlist_id, mode, normalized_query)
        .offset(offset as u64)
        .limit(limit as u64)
        .all(database)
        .await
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
    let mut hasher = Sha256::new();
    let mut buffer = String::with_capacity(32);
    let _ = write!(buffer, "{watchlist_id}:{}:", mode.as_str());
    hasher.update(buffer.as_bytes());
    for (index, item_id) in ids.iter().enumerate() {
        buffer.clear();
        if index > 0 {
            buffer.push(',');
        }
        let _ = write!(buffer, "{item_id}");
        hasher.update(buffer.as_bytes());
    }
    Ok(format!("sha256:{:x}", hasher.finalize()))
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

pub(super) async fn grouped_titles_page<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    normalized_query: &str,
    offset: usize,
    limit: usize,
) -> Result<Vec<GroupedTitle>, DbErr> {
    use watchlist_items::Column;
    let group_title = Func::coalesce([Expr::col(Column::ParentTitle), Expr::col(Column::Title)]);
    let group_id = Func::coalesce([Expr::col(Column::ParentId), Expr::col(Column::TmdbId)]);

    let mut select = Query::select();
    select
        .expr_as(group_title, Alias::new("group_title"))
        .expr_as(group_id, Alias::new("group_id"))
        .column(Column::Source)
        .column(Column::MediaType)
        .expr_as(Func::count(Expr::col(Asterisk)), Alias::new("match_count"))
        .from(watchlist_items::Entity)
        .and_where(Expr::col(Column::WatchlistId).eq(watchlist_id));
    if !normalized_query.is_empty() {
        let has = |column: Column| {
            Expr::expr(
                Func::cust("instr")
                    .arg(Func::lower(Expr::col(column)))
                    .arg(normalized_query),
            )
            .gt(0)
        };
        select.and_where(
            has(Column::Title)
                .or(has(Column::ParentTitle))
                .or(has(Column::Episode)),
        );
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

    let rows = database.query_all(&select).await?;
    rows.into_iter()
        .map(|row| {
            let title: String = row.try_get_by_index(0)?;
            let provider_id: String = row.try_get_by_index(1)?;
            let source: String = row.try_get_by_index(2)?;
            let media_type: MediaType = row.try_get_by_index(3)?;
            let count: i64 = row.try_get_by_index(4)?;
            Ok(GroupedTitle {
                source,
                provider_id,
                media_type,
                title,
                matching_item_count: count as usize,
            })
        })
        .collect()
}
