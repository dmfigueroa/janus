use super::{CooldownCutoff, MediaType, WatchlistRecord, WatchlistSummary};
use crate::database::entities::{watchlist_items, watchlists};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, FromQueryResult, Order, QueryFilter,
    QueryOrder, QuerySelect, QueryTrait, Select,
    sea_query::{
        Alias, CaseStatement, Expr, ExprTrait, Query, SelectStatement, SimpleExpr,
        SubQueryStatement, WindowStatement,
    },
};

pub use crate::database::entities::item_order_mode::ItemOrderMode;

pub(crate) const NEXT_MEDIA_TYPE: &str = "next_media_type";
const RANK_UPDATE_CHUNK_SIZE: usize = 400;

impl ItemOrderMode {
    pub(crate) fn order_exprs(self) -> Vec<SimpleExpr> {
        use watchlist_items::Column;
        let missing = Expr::case(
            Expr::col(Column::ReleaseDate)
                .is_null()
                .or(Expr::col(Column::ReleaseDate).eq("")),
            1,
        )
        .finally(0)
        .into();
        match self {
            Self::Release => vec![
                missing,
                Expr::col(Column::ReleaseDate),
                Expr::col(Column::Id),
            ],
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
    pub(crate) fn next_unwatched_media_type(self) -> SimpleExpr {
        use watchlist_items::Column;
        let mut select = Query::select();
        select
            .column(Column::MediaType)
            .from(watchlist_items::Entity)
            .and_where(
                Expr::col((watchlist_items::Entity, Column::WatchlistId))
                    .equals((watchlists::Entity, watchlists::Column::Id)),
            )
            .and_where(Expr::col(Column::IsWatched).eq(false))
            .limit(1);
        for expr in self.order_exprs() {
            select.order_by_expr(expr, Order::Asc);
        }
        SimpleExpr::SubQuery(None, Box::new(SubQueryStatement::SelectStatement(select)))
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
        let select = watchlists::Entity::find()
            .expr_as(next_unwatched_media_type(), NEXT_MEDIA_TYPE)
            .into_query();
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
        let mut ranks = Self::load_all(database).await?;
        ranks.sort_by(|l, r| l.watchlist.compare_recency(&r.watchlist));
        Ok(ranks)
    }
}

pub(crate) fn select_rotating_watchlists(cutoff: &CooldownCutoff) -> SelectStatement {
    use watchlists::Column;
    Query::select()
        .columns([Column::Id, Column::LastWatchedAt, Column::CreatedAt])
        .expr_as(next_unwatched_media_type(), Alias::new(NEXT_MEDIA_TYPE))
        .from(watchlists::Entity)
        .and_where(Column::PausedAt.is_null())
        .cond_where(cutoff.admits())
        .to_owned()
}

pub(crate) fn next_unwatched_media_type() -> SimpleExpr {
    Expr::case(
        watchlists::Column::ItemOrderMode.eq(ItemOrderMode::Release),
        ItemOrderMode::Release.next_unwatched_media_type(),
    )
    .finally(ItemOrderMode::Custom.next_unwatched_media_type())
    .into()
}

pub(crate) fn is_dense(ranks: impl IntoIterator<Item = Option<i64>>) -> bool {
    ranks
        .into_iter()
        .enumerate()
        .all(|(i, rank)| rank == Some(i as i64 + 1))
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
            .fold(CaseStatement::new(), |case, &(id, rank)| {
                case.case(Expr::col(Column::Id).eq(id), rank)
            });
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
    use sea_orm::DbBackend;

    #[test]
    fn custom_order_keeps_null_ranks_last_and_falls_back_to_release_date_and_id() {
        let sql = ItemOrderMode::Custom
            .apply_order(watchlist_items::Entity::find())
            .build(DbBackend::Sqlite)
            .to_string();
        let (_, order) = sql.split_once("ORDER BY ").expect("ORDER BY clause");
        assert!(
            order.starts_with(r#""custom_rank" IS NULL ASC, "custom_rank" ASC"#),
            "{order}"
        );
        assert!(
            order.ends_with(r#""release_date" ASC, "id" ASC"#),
            "{order}"
        );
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
            let expected = ranks.iter().enumerate().all(|(i, &rank)| rank == Some(i64::try_from(i + 1).unwrap()));
            prop_assert_eq!(is_dense(ranks), expected);
        }
    }
}
