use crate::database::entities::watchlist_items;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter,
    sea_query::{CaseStatement, Expr, ExprTrait},
};

const RANK_UPDATE_CHUNK_SIZE: usize = 400;

pub(crate) fn is_dense(ranks: impl IntoIterator<Item = Option<i64>>) -> bool {
    ranks
        .into_iter()
        .enumerate()
        .all(|(index, rank)| rank == Some(index as i64 + 1))
}

pub(crate) async fn shift_from<C: ConnectionTrait>(
    connection: &C,
    watchlist_id: i64,
    start_rank: i64,
    delta: i64,
) -> Result<(), DbErr> {
    if delta == 0 {
        return Ok(());
    }
    watchlist_items::Entity::update_many()
        .col_expr(
            watchlist_items::Column::CustomRank,
            Expr::col(watchlist_items::Column::CustomRank).add(delta),
        )
        .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
        .filter(watchlist_items::Column::CustomRank.gte(start_rank))
        .exec(connection)
        .await?;
    Ok(())
}

pub(crate) async fn shift_range<C: ConnectionTrait>(
    connection: &C,
    watchlist_id: i64,
    low: i64,
    high: i64,
    delta: i64,
) -> Result<(), DbErr> {
    if delta == 0 || low > high {
        return Ok(());
    }
    watchlist_items::Entity::update_many()
        .col_expr(
            watchlist_items::Column::CustomRank,
            Expr::col(watchlist_items::Column::CustomRank).add(delta),
        )
        .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
        .filter(watchlist_items::Column::CustomRank.gte(low))
        .filter(watchlist_items::Column::CustomRank.lte(high))
        .exec(connection)
        .await?;
    Ok(())
}

pub(crate) async fn set_single<C: ConnectionTrait>(
    connection: &C,
    watchlist_id: i64,
    item_id: i64,
    rank: i64,
) -> Result<(), DbErr> {
    watchlist_items::Entity::update_many()
        .col_expr(watchlist_items::Column::CustomRank, Expr::val(rank))
        .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
        .filter(watchlist_items::Column::Id.eq(item_id))
        .exec(connection)
        .await?;
    Ok(())
}

pub(crate) async fn assign_chunked<C: ConnectionTrait>(
    connection: &C,
    watchlist_id: i64,
    updates: &[(i64, i64)],
) -> Result<(), DbErr> {
    for chunk in updates.chunks(RANK_UPDATE_CHUNK_SIZE) {
        let rank_case = chunk
            .iter()
            .fold(CaseStatement::new(), |case, &(item_id, rank)| {
                case.case(Expr::col(watchlist_items::Column::Id).eq(item_id), rank)
            });
        watchlist_items::Entity::update_many()
            .col_expr(watchlist_items::Column::CustomRank, rank_case.into())
            .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
            .filter(watchlist_items::Column::Id.is_in(chunk.iter().map(|&(item_id, _)| item_id)))
            .exec(connection)
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn empty_sequence_is_dense() {
        assert!(is_dense(std::iter::empty()));
    }

    proptest! {
        #[test]
        fn is_dense_holds_iff_ranks_equal_one_through_len(
            ranks in prop::collection::vec(prop::option::of(-5_i64..20), 0..25),
        ) {
            let expected = ranks
                .iter()
                .enumerate()
                .all(|(index, &rank)| rank == Some(i64::try_from(index + 1).unwrap()));
            prop_assert_eq!(is_dense(ranks), expected);
        }
    }
}
