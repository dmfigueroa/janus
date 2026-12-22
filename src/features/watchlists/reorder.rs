use super::storage::{bump_revision, immediate};
use super::{ItemOrderMode, Watchlists};
use crate::database::entities::watchlist_items::{Column, Entity};
use sea_orm::{ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QuerySelect, TransactionTrait};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reorder {
    pub moved_item_id: i64,
    pub reference_item_id: i64,
    pub position: ReorderPosition,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ReorderPosition {
    Before,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReorderFailure {
    NotFound,
    NotCustomMode,
    InvalidReorder,
    InvalidItem,
    InvalidReference,
}

impl ReorderFailure {
    pub fn code(self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::NotCustomMode => "not_custom_mode",
            Self::InvalidReorder => "invalid_reorder",
            Self::InvalidItem => "invalid_item",
            Self::InvalidReference => "invalid_reference",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::NotFound => "Watchlist not found.",
            Self::NotCustomMode => "Reordering is only available in custom mode",
            Self::InvalidReorder => "Moved item and reference item must differ",
            Self::InvalidItem => "Moved item does not belong to this watchlist",
            Self::InvalidReference => "Reference item does not belong to this watchlist",
        }
    }
}

pub enum ReorderOutcome {
    Reordered,
    Rejected(ReorderFailure),
}

impl Watchlists {
    pub async fn reorder(&self, id: i64, input: Reorder) -> Result<ReorderOutcome, DbErr> {
        if input.moved_item_id == input.reference_item_id {
            return Ok(ReorderOutcome::Rejected(ReorderFailure::InvalidReorder));
        }
        let transaction = self.0.begin_with_options(immediate()).await?;
        let outcome = reorder_in(&transaction, id, input).await?;
        if matches!(outcome, ReorderOutcome::Reordered) {
            bump_revision(&transaction, id).await?;
            transaction.commit().await?;
        }
        Ok(outcome)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ReorderPlan {
    Noop,
    DenseShift { low: i64, high: i64, delta: i64, moved_id: i64, moved_rank: i64 },
    Renumber(Vec<(i64, i64)>),
}

pub(crate) fn plan_reorder(items: &[(i64, Option<i64>)], input: &Reorder) -> Result<ReorderPlan, ReorderFailure> {
    if input.moved_item_id == input.reference_item_id {
        return Err(ReorderFailure::InvalidReorder);
    }
    let dense = item_order::is_dense(items.iter().map(|&(_, rank)| rank));
    let source_index =
        items.iter().position(|(id, _)| *id == input.moved_item_id).ok_or(ReorderFailure::InvalidItem)?;
    let mut reordered = items.to_vec();
    let moved = reordered.remove(source_index);
    let reference_index =
        reordered.iter().position(|(id, _)| *id == input.reference_item_id).ok_or(ReorderFailure::InvalidReference)?;
    let destination_index = reference_index + usize::from(input.position == ReorderPosition::After);
    if dense {
        if source_index == destination_index {
            return Ok(ReorderPlan::Noop);
        }
        let (low, high, delta) = if source_index < destination_index {
            (source_index as i64 + 2, destination_index as i64 + 1, -1_i64)
        } else {
            (destination_index as i64 + 1, source_index as i64, 1_i64)
        };
        return Ok(ReorderPlan::DenseShift {
            low,
            high,
            delta,
            moved_id: input.moved_item_id,
            moved_rank: destination_index as i64 + 1,
        });
    }
    reordered.insert(destination_index, moved);
    let changed = reordered
        .iter()
        .zip(1_i64..)
        .filter_map(|((id, current), next)| (*current != Some(next)).then_some((*id, next)))
        .collect();
    Ok(ReorderPlan::Renumber(changed))
}

pub(crate) async fn reorder_in<C: ConnectionTrait>(
    transaction: &C,

    id: i64,

    input: Reorder,
) -> Result<ReorderOutcome, DbErr> {
    if input.moved_item_id == input.reference_item_id {
        return Ok(ReorderOutcome::Rejected(ReorderFailure::InvalidReorder));
    }
    let Some(mode) = super::storage::item_order_mode(transaction, id).await? else {
        return Ok(ReorderOutcome::Rejected(ReorderFailure::NotFound));
    };
    if mode != ItemOrderMode::Custom {
        return Ok(ReorderOutcome::Rejected(ReorderFailure::NotCustomMode));
    }
    if let Some(outcome) = try_dense_reorder_in(transaction, id, &input).await? {
        return Ok(outcome);
    }
    let items: Vec<(i64, Option<i64>)> = mode
        .apply_order(
            Entity::find().select_only().columns([Column::Id, Column::CustomRank]).filter(Column::WatchlistId.eq(id)),
        )
        .into_tuple()
        .all(transaction)
        .await?;
    match plan_reorder(&items, &input) {
        Err(failure) => return Ok(ReorderOutcome::Rejected(failure)),
        Ok(ReorderPlan::Noop) => {}
        Ok(ReorderPlan::DenseShift { low, high, delta, moved_id, moved_rank }) => {
            item_order::shift(transaction, id, low, Some(high), delta).await?;
            item_order::set_single(transaction, id, moved_id, moved_rank).await?;
        }
        Ok(ReorderPlan::Renumber(changed)) => item_order::assign_chunked(transaction, id, &changed).await?,
    }
    Ok(ReorderOutcome::Reordered)
}

async fn try_dense_reorder_in<C: ConnectionTrait>(
    transaction: &C,
    watchlist_id: i64,
    input: &Reorder,
) -> Result<Option<ReorderOutcome>, DbErr> {
    use sea_orm::sea_query::{Expr, ExprTrait, Func, Query};
    let stats_query = Query::select()
        .expr(Func::count(Expr::col(Column::Id)))
        .expr(Func::count_distinct(Expr::col(Column::CustomRank)))
        .expr(Func::min(Expr::col(Column::CustomRank)))
        .expr(Func::max(Expr::col(Column::CustomRank)))
        .from(Entity)
        .and_where(Expr::col(Column::WatchlistId).eq(watchlist_id))
        .to_owned();
    let Some(row) = transaction.query_one(&stats_query).await? else {
        return Ok(None);
    };
    let total: i64 = row.try_get_by_index(0)?;
    let distinct_ranks: i64 = row.try_get_by_index(1)?;
    let min_rank: Option<i64> = row.try_get_by_index(2)?;
    let max_rank: Option<i64> = row.try_get_by_index(3)?;
    if total <= 0 || distinct_ranks != total || min_rank != Some(1) || max_rank != Some(total) {
        return Ok(None);
    }
    let endpoints: Vec<(i64, Option<i64>)> = Entity::find()
        .select_only()
        .columns([Column::Id, Column::CustomRank])
        .filter(Column::WatchlistId.eq(watchlist_id))
        .filter(Column::Id.is_in([input.moved_item_id, input.reference_item_id]))
        .into_tuple()
        .all(transaction)
        .await?;
    let Some(moved_rank) =
        endpoints.iter().find_map(|&(item_id, rank)| (item_id == input.moved_item_id).then_some(rank).flatten())
    else {
        return Ok(Some(ReorderOutcome::Rejected(ReorderFailure::InvalidItem)));
    };
    let Some(reference_rank) =
        endpoints.iter().find_map(|&(item_id, rank)| (item_id == input.reference_item_id).then_some(rank).flatten())
    else {
        return Ok(Some(ReorderOutcome::Rejected(ReorderFailure::InvalidReference)));
    };
    let source_index = moved_rank - 1;
    let reference_index = if reference_rank > moved_rank { reference_rank - 2 } else { reference_rank - 1 };
    let destination_index = reference_index + i64::from(input.position == ReorderPosition::After);
    if source_index != destination_index {
        let (low, high, delta) = if source_index < destination_index {
            (source_index + 2, destination_index + 1, -1_i64)
        } else {
            (destination_index + 1, source_index, 1_i64)
        };
        item_order::shift(transaction, watchlist_id, low, Some(high), delta).await?;
        item_order::set_single(transaction, watchlist_id, input.moved_item_id, destination_index + 1).await?;
    }
    Ok(Some(ReorderOutcome::Reordered))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::HashMap;

    fn apply_plan(items: &[(i64, Option<i64>)], plan: &ReorderPlan) -> Vec<(i64, Option<i64>)> {
        let mut updated = items.to_vec();
        match plan {
            ReorderPlan::Noop => {}
            ReorderPlan::DenseShift { low, high, delta, moved_id, moved_rank } => {
                for (id, rank) in &mut updated {
                    if id == moved_id {
                        *rank = Some(*moved_rank);
                    } else if let Some(value) = rank
                        && (*low..=*high).contains(value)
                    {
                        *value += *delta;
                    }
                }
            }
            ReorderPlan::Renumber(changes) => {
                let map: HashMap<i64, i64> = changes.iter().copied().collect();
                for (id, rank) in &mut updated {
                    if let Some(&next) = map.get(id) {
                        *rank = Some(next);
                    }
                }
            }
        }
        updated.sort_by_key(|&(id, rank)| (rank.is_none(), rank.unwrap_or(i64::MAX), id));
        updated
    }

    fn oracle_order(items: &[(i64, Option<i64>)], input: &Reorder) -> Vec<(i64, Option<i64>)> {
        let mut ids: Vec<i64> = items.iter().map(|&(id, _)| id).collect();
        let source = ids.iter().position(|&id| id == input.moved_item_id).unwrap();
        let moved = ids.remove(source);
        let reference = ids.iter().position(|&id| id == input.reference_item_id).unwrap();
        ids.insert(reference + usize::from(input.position == ReorderPosition::After), moved);
        ids.into_iter().zip(1_i64..).map(|(id, rank)| (id, Some(rank))).collect()
    }

    fn req(moved_item_id: i64, reference_item_id: i64, after: bool) -> Reorder {
        Reorder {
            moved_item_id,
            reference_item_id,
            position: if after { ReorderPosition::After } else { ReorderPosition::Before },
        }
    }

    fn pick_reorder(items: &[(i64, Option<i64>)], moved_raw: usize, ref_raw: usize, after: bool) -> Reorder {
        let moved = moved_raw % items.len();
        let offset = ref_raw % (items.len() - 1);
        req(items[moved].0, items[if offset >= moved { offset + 1 } else { offset }].0, after)
    }

    #[test]
    fn plan_reorder_rejects_and_repairs() {
        let items = vec![(1, Some(1)), (2, Some(2)), (3, Some(3))];
        assert_eq!(plan_reorder(&items, &req(2, 2, false)), Err(ReorderFailure::InvalidReorder));
        assert_eq!(plan_reorder(&items, &req(99, 2, true)), Err(ReorderFailure::InvalidItem));
        assert_eq!(plan_reorder(&items, &req(2, 99, true)), Err(ReorderFailure::InvalidReference));
        let dense = vec![(10, Some(1)), (20, Some(2)), (30, Some(3))];
        assert_eq!(plan_reorder(&dense, &req(20, 10, true)).unwrap(), ReorderPlan::Noop);
        let gapped = vec![(10, Some(1)), (20, Some(10)), (30, None)];
        assert_eq!(
            apply_plan(&gapped, &plan_reorder(&gapped, &req(20, 10, true)).unwrap()),
            vec![(10, Some(1)), (20, Some(2)), (30, Some(3))]
        );
    }

    proptest! {
        #[test]
        fn dense_and_sparse_reorders_match_oracle_and_produce_contiguous_ranks(
            ranks in prop::collection::vec(prop::option::of(0_i64..40), 2..35),
            moved_raw in any::<usize>(), ref_raw in any::<usize>(), after in any::<bool>(),
        ) {
            let items: Vec<_> = ranks.into_iter().enumerate().map(|(index, rank)| (i64::try_from(index + 1).unwrap(), rank)).collect();
            let input = pick_reorder(&items, moved_raw, ref_raw, after);
            let actual = apply_plan(&items, &plan_reorder(&items, &input).unwrap());
            prop_assert_eq!(&actual, &oracle_order(&items, &input));
            prop_assert!(item_order::is_dense(actual.iter().map(|&(_, rank)| rank)));
        }
        #[test]
        fn dense_inputs_always_use_range_shift_or_noop(len in 2_usize..40, moved_raw in any::<usize>(), ref_raw in any::<usize>(), after in any::<bool>()) {
            let items: Vec<_> = (1..=i64::try_from(len).unwrap()).map(|rank| (rank * 10, Some(rank))).collect();
            let input = pick_reorder(&items, moved_raw, ref_raw, after);
            let plan = plan_reorder(&items, &input).unwrap();
            let is_shift = matches!(plan, ReorderPlan::Noop | ReorderPlan::DenseShift { .. });
            prop_assert!(is_shift);
            prop_assert_eq!(apply_plan(&items, &plan), oracle_order(&items, &input));
        }
    }
}

pub(crate) mod item_order {
    use super::super::{CooldownCutoff, MediaType, WatchlistRecord, WatchlistSummary};
    pub use crate::database::entities::item_order_mode::ItemOrderMode;
    use crate::database::entities::{watchlist_items, watchlist_stats, watchlists};
    use sea_orm::{FromQueryResult, QueryOrder, Select, prelude::*, sea_query::*};

    pub(crate) const NEXT_MEDIA_TYPE: &str = "next_media_type";
    const RANK_UPDATE_CHUNK_SIZE: usize = 400;

    impl ItemOrderMode {
        pub(crate) fn order_exprs(self) -> Vec<SimpleExpr> {
            use watchlist_items::Column;
            let missing = Expr::cust("CASE WHEN release_date IS NULL OR release_date = '' THEN 1 ELSE 0 END");
            match self {
                Self::Release => vec![missing, Expr::col(Column::ReleaseDate), Expr::col(Column::Id)],
                Self::Custom => vec![
                    Expr::col(Column::CustomRank).is_null(),
                    Expr::col(Column::CustomRank),
                    missing,
                    Expr::col(Column::ReleaseDate),
                    Expr::col(Column::Id),
                ],
            }
        }

        pub(crate) fn apply_order<E: EntityTrait>(self, mut query: Select<E>) -> Select<E> {
            for expr in self.order_exprs() {
                query = query.order_by(expr, Order::Asc);
            }
            query
        }

        pub(crate) fn apply_window_order(self, window: &mut WindowStatement) {
            for expr in self.order_exprs() {
                window.order_by_expr(expr, Order::Asc);
            }
        }
    }

    #[derive(Clone, Debug)]
    pub(crate) struct WatchlistRank {
        pub watchlist: WatchlistRecord,
        pub next_media_type: Option<MediaType>,
    }

    impl From<&WatchlistSummary> for WatchlistRank {
        fn from(summary: &WatchlistSummary) -> Self {
            Self {
                watchlist: summary.watchlist.clone(),
                next_media_type: summary.stats.next_unwatched.as_ref().map(|i| i.media_type),
            }
        }
    }

    impl WatchlistRank {
        pub(crate) async fn load_all<C: ConnectionTrait>(database: &C) -> Result<Vec<Self>, DbErr> {
            let select = Query::select()
                .expr(Expr::col((watchlists::Entity, Asterisk)))
                .expr_as(
                    Expr::col((watchlist_stats::Entity, watchlist_stats::Column::NextMediaType)),
                    Alias::new(NEXT_MEDIA_TYPE),
                )
                .from(watchlists::Entity)
                .left_join(
                    watchlist_stats::Entity,
                    Expr::col((watchlist_stats::Entity, watchlist_stats::Column::WatchlistId))
                        .equals((watchlists::Entity, watchlists::Column::Id)),
                )
                .order_by((watchlists::Entity, watchlists::Column::LastWatchedAt), Order::Asc)
                .order_by((watchlists::Entity, watchlists::Column::CreatedAt), Order::Asc)
                .order_by((watchlists::Entity, watchlists::Column::Id), Order::Asc)
                .to_owned();
            database
                .query_all(&select)
                .await?
                .iter()
                .map(|row| {
                    Ok(Self {
                        watchlist: WatchlistRecord::from_query_result(row, "")?,
                        next_media_type: row.try_get("", NEXT_MEDIA_TYPE)?,
                    })
                })
                .collect()
        }

        pub(crate) async fn load_sorted<C: ConnectionTrait>(database: &C) -> Result<Vec<Self>, DbErr> {
            Self::load_all(database).await
        }
    }

    pub(crate) fn select_rotating_watchlists(cutoff: &CooldownCutoff) -> SelectStatement {
        use watchlists::Column;
        Query::select()
            .column((watchlists::Entity, Column::Id))
            .expr_as(
                Expr::col((watchlist_stats::Entity, watchlist_stats::Column::NextMediaType)),
                Alias::new(NEXT_MEDIA_TYPE),
            )
            .from(watchlists::Entity)
            .inner_join(
                watchlist_stats::Entity,
                Expr::col((watchlist_stats::Entity, watchlist_stats::Column::WatchlistId))
                    .equals((watchlists::Entity, Column::Id)),
            )
            .and_where(Expr::col((watchlists::Entity, Column::PausedAt)).is_null())
            .and_where(Expr::col((watchlist_stats::Entity, watchlist_stats::Column::NextMediaType)).is_not_null())
            .cond_where(cutoff.admits())
            .order_by((watchlists::Entity, Column::LastWatchedAt), Order::Asc)
            .order_by((watchlists::Entity, Column::CreatedAt), Order::Asc)
            .order_by((watchlists::Entity, Column::Id), Order::Asc)
            .to_owned()
    }

    pub(crate) fn is_dense(ranks: impl IntoIterator<Item = Option<i64>>) -> bool {
        ranks.into_iter().enumerate().all(|(i, rank)| rank == Some(i as i64 + 1))
    }

    pub(crate) async fn shift<C: ConnectionTrait>(
        connection: &C,

        watchlist_id: i64,

        low: i64,

        high: Option<i64>,

        delta: i64,
    ) -> Result<(), DbErr> {
        use watchlist_items::Column;
        if delta == 0 || high.is_some_and(|high| low > high) {
            return Ok(());
        }
        let mut update = watchlist_items::Entity::update_many()
            .col_expr(Column::CustomRank, Expr::col(Column::CustomRank).add(delta))
            .filter(Column::WatchlistId.eq(watchlist_id))
            .filter(Column::CustomRank.gte(low));
        if let Some(high) = high {
            update = update.filter(Column::CustomRank.lte(high));
        }
        update.exec(connection).await?;
        Ok(())
    }

    pub(crate) async fn set_single<C: ConnectionTrait>(
        connection: &C,

        watchlist_id: i64,

        item_id: i64,

        rank: i64,
    ) -> Result<(), DbErr> {
        use watchlist_items::Column;
        watchlist_items::Entity::update_many()
            .col_expr(Column::CustomRank, Expr::val(rank))
            .filter(Column::WatchlistId.eq(watchlist_id))
            .filter(Column::Id.eq(item_id))
            .exec(connection)
            .await?;
        Ok(())
    }

    pub(crate) async fn assign_chunked<C: ConnectionTrait>(
        connection: &C,

        watchlist_id: i64,

        updates: &[(i64, i64)],
    ) -> Result<(), DbErr> {
        use watchlist_items::Column;
        for chunk in updates.chunks(RANK_UPDATE_CHUNK_SIZE) {
            let rank_case = chunk
                .iter()
                .fold(CaseStatement::new(), |case, &(id, rank)| case.case(Expr::col(Column::Id).eq(id), rank));
            watchlist_items::Entity::update_many()
                .col_expr(Column::CustomRank, rank_case.into())
                .filter(Column::WatchlistId.eq(watchlist_id))
                .filter(Column::Id.is_in(chunk.iter().map(|&(id, _)| id)))
                .exec(connection)
                .await?;
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use proptest::prelude::*;
        use sea_orm::{DbBackend, QueryTrait};

        #[test]
        fn custom_order_keeps_null_ranks_last_and_falls_back_to_release_date_and_id() {
            let sql =
                ItemOrderMode::Custom.apply_order(watchlist_items::Entity::find()).build(DbBackend::Sqlite).to_string();
            let (_, order) = sql.split_once("ORDER BY ").expect("ORDER BY clause");
            assert!(order.starts_with(r#""custom_rank" IS NULL ASC, "custom_rank" ASC"#), "{order}");
            assert!(order.ends_with(r#""release_date" ASC, "id" ASC"#), "{order}");
        }

        #[test]
        fn empty_sequence_is_dense() {
            assert!(is_dense(std::iter::empty()));
        }

        proptest! {
            #[test]
            fn is_dense_holds_iff_ranks_equal_one_through_len(
                ranks in prop::collection::vec(prop::option::of(-5_i64..20), 0..25),
            ) {
                let expected = ranks.iter().enumerate().all(|(i, &rank)| rank == Some(TryFrom::try_from(i + 1).unwrap()));
                prop_assert_eq!(is_dense(ranks), expected);
            }
        }
    }
}
