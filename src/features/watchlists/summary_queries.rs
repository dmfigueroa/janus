use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, Order, QueryFilter, QuerySelect,
    TransactionTrait,
    sea_query::{CaseStatement, Expr, ExprTrait, Func, Query, SimpleExpr, SubQueryStatement},
};
use std::collections::HashMap;

use crate::database::entities::{watchlist_items, watchlists};

use super::ItemOrderMode;
use super::Watchlists;
use super::snapshot::{WatchlistItem, WatchlistRecord};
use super::storage::{self, ItemCounts};
use super::summary::{self, SummarySelection, WatchlistSummary};

pub(crate) struct CountedWatchlist {
    pub watchlist: WatchlistRecord,
    pub total_items: i64,
}

impl Watchlists {
    pub(crate) async fn records(&self) -> Result<Vec<WatchlistRecord>, DbErr> {
        storage::all_watchlists(&self.0).await
    }

    pub(crate) async fn counted_records(&self) -> Result<Vec<CountedWatchlist>, DbErr> {
        let transaction = self.0.begin().await?;
        let mut headers = storage::all_watchlists(&transaction).await?;
        headers.sort_by(WatchlistRecord::compare_recency);
        let counts = total_counts(&transaction, None).await?;
        transaction.commit().await?;
        Ok(attach_counts(headers, &counts))
    }

    pub(crate) async fn counted_records_by_ids(
        &self,
        ids: &[i64],
    ) -> Result<Vec<CountedWatchlist>, DbErr> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let transaction = self.0.begin().await?;
        let headers = watchlists::Entity::find()
            .filter(watchlists::Column::Id.is_in(ids.iter().copied()))
            .all(&transaction)
            .await?;
        let found_ids: Vec<i64> = headers.iter().map(|header| header.id).collect();
        let counts = total_counts(&transaction, Some(&found_ids)).await?;
        transaction.commit().await?;
        Ok(attach_counts(headers, &counts))
    }

    pub(crate) async fn counted_records_for_move(
        &self,
        exclude_id: i64,
        lowercase_needle: &str,
    ) -> Result<Vec<CountedWatchlist>, DbErr> {
        let transaction = self.0.begin().await?;
        let mut headers: Vec<WatchlistRecord> = storage::all_watchlists(&transaction)
            .await?
            .into_iter()
            .filter(|watchlist| {
                watchlist.id != exclude_id
                    && (lowercase_needle.is_empty()
                        || watchlist.name.to_lowercase().contains(lowercase_needle))
            })
            .collect();
        headers.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| right.id.cmp(&left.id))
        });
        let ids: Vec<i64> = headers.iter().map(|header| header.id).collect();
        let counts = total_counts(&transaction, Some(&ids)).await?;
        transaction.commit().await?;
        Ok(attach_counts(headers, &counts))
    }
}

fn attach_counts(
    headers: Vec<WatchlistRecord>,
    counts: &HashMap<i64, i64>,
) -> Vec<CountedWatchlist> {
    headers
        .into_iter()
        .map(|watchlist| {
            let total_items = counts.get(&watchlist.id).copied().unwrap_or(0);
            CountedWatchlist {
                watchlist,
                total_items,
            }
        })
        .collect()
}

pub(crate) async fn counts_for<C: ConnectionTrait>(
    database: &C,
    watchlist_ids: &[i64],
) -> Result<HashMap<i64, ItemCounts>, DbErr> {
    if watchlist_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let watched_case = Expr::case(Expr::col(watchlist_items::Column::IsWatched), 1).finally(0);
    let rows: Vec<(i64, i64, i64)> = watchlist_items::Entity::find()
        .select_only()
        .column(watchlist_items::Column::WatchlistId)
        .column_as(watchlist_items::Column::Id.count(), "total")
        .expr_as(Func::sum(watched_case), "watched")
        .filter(watchlist_items::Column::WatchlistId.is_in(watchlist_ids.iter().copied()))
        .group_by(watchlist_items::Column::WatchlistId)
        .into_tuple()
        .all(database)
        .await?;
    Ok(rows
        .into_iter()
        .map(|(id, total_items, watched_items)| {
            (
                id,
                ItemCounts {
                    total_items,
                    watched_items,
                },
            )
        })
        .collect())
}

async fn total_counts<C: ConnectionTrait>(
    database: &C,
    watchlist_ids: Option<&[i64]>,
) -> Result<HashMap<i64, i64>, DbErr> {
    let mut query = watchlist_items::Entity::find()
        .select_only()
        .column(watchlist_items::Column::WatchlistId)
        .column_as(watchlist_items::Column::Id.count(), "total")
        .group_by(watchlist_items::Column::WatchlistId);
    if let Some(ids) = watchlist_ids {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        query = query.filter(watchlist_items::Column::WatchlistId.is_in(ids.iter().copied()));
    }
    Ok(query
        .into_tuple::<(i64, i64)>()
        .all(database)
        .await?
        .into_iter()
        .collect())
}

pub(crate) async fn has_unwatched_item<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
) -> Result<bool, DbErr> {
    let found = watchlist_items::Entity::find()
        .select_only()
        .column(watchlist_items::Column::Id)
        .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
        .filter(watchlist_items::Column::IsWatched.eq(false))
        .into_tuple::<i64>()
        .one(database)
        .await?;
    Ok(found.is_some())
}

fn pick_summary_item_id(mode: ItemOrderMode) -> SimpleExpr {
    let mut pick_id = Query::select();
    pick_id
        .column((watchlist_items::Entity, watchlist_items::Column::Id))
        .from(watchlist_items::Entity)
        .and_where(
            Expr::col((
                watchlist_items::Entity,
                watchlist_items::Column::WatchlistId,
            ))
            .equals((watchlists::Entity, watchlists::Column::Id)),
        )
        .order_by(
            (watchlist_items::Entity, watchlist_items::Column::IsWatched),
            Order::Asc,
        )
        .limit(1);
    for expr in mode.order_exprs() {
        pick_id.order_by_expr(expr, Order::Asc);
    }
    SimpleExpr::SubQuery(None, Box::new(SubQueryStatement::SelectStatement(pick_id)))
}

async fn summary_selections<C: ConnectionTrait>(
    database: &C,
    watchlist_ids: &[i64],
) -> Result<HashMap<i64, WatchlistItem>, DbErr> {
    if watchlist_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let chosen_id = CaseStatement::new()
        .case(
            Expr::col((watchlists::Entity, watchlists::Column::ItemOrderMode))
                .eq(ItemOrderMode::Custom.as_str()),
            pick_summary_item_id(ItemOrderMode::Custom),
        )
        .finally(pick_summary_item_id(ItemOrderMode::Release));
    let selected_ids = Query::select()
        .expr(chosen_id)
        .from(watchlists::Entity)
        .and_where(
            Expr::col((watchlists::Entity, watchlists::Column::Id))
                .is_in(watchlist_ids.iter().copied()),
        )
        .to_owned();
    let rows = watchlist_items::Entity::find()
        .filter(
            Expr::col((watchlist_items::Entity, watchlist_items::Column::Id))
                .in_subquery(selected_ids),
        )
        .all(database)
        .await?;
    Ok(rows
        .into_iter()
        .map(|item| (item.watchlist_id, item))
        .collect())
}

pub(crate) async fn all_summaries_in<C: ConnectionTrait>(
    database: &C,
) -> Result<Vec<WatchlistSummary>, DbErr> {
    let headers = storage::all_watchlists(database).await?;
    let ids: Vec<i64> = headers.iter().map(|header| header.id).collect();
    hydrate(database, headers, &ids).await
}

pub(crate) async fn summaries_by_ids<C: ConnectionTrait>(
    database: &C,
    ids: &[i64],
) -> Result<Vec<WatchlistSummary>, DbErr> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let headers = watchlists::Entity::find()
        .filter(watchlists::Column::Id.is_in(ids.iter().copied()))
        .all(database)
        .await?;
    hydrate(database, headers, ids).await
}

pub(crate) async fn hydrate<C: ConnectionTrait>(
    database: &C,
    headers: Vec<WatchlistRecord>,
    ids: &[i64],
) -> Result<Vec<WatchlistSummary>, DbErr> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let counts = counts_for(database, ids).await?;
    hydrate_with_counts(database, headers, &counts, ids).await
}

pub(crate) async fn hydrate_with_counts<C: ConnectionTrait>(
    database: &C,
    headers: Vec<WatchlistRecord>,
    counts: &HashMap<i64, ItemCounts>,
    ids: &[i64],
) -> Result<Vec<WatchlistSummary>, DbErr> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut headers_by_id: HashMap<_, _> = headers
        .into_iter()
        .map(|header| (header.id, header))
        .collect();
    let non_empty_ids: Vec<i64> = ids
        .iter()
        .copied()
        .filter(|id| {
            counts.get(id).is_some_and(|count| count.total_items > 0)
                && headers_by_id.contains_key(id)
        })
        .collect();
    let mut selections = summary_selections(database, &non_empty_ids).await?;
    Ok(ids
        .iter()
        .filter_map(|id| {
            let header = headers_by_id.remove(id)?;
            let counts = counts.get(id).copied().unwrap_or_default();
            let selection = selections
                .remove(id)
                .map(SummarySelection::from_selected_item)
                .unwrap_or_else(|| SummarySelection::new(None, None));
            Some(WatchlistSummary {
                watchlist: header,
                stats: summary::build_stats(counts.total_items, counts.watched_items, selection),
            })
        })
        .collect())
}
