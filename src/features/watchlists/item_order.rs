//! Stored watchlist item order: the persisted order mode and the query expressions
//! that reproduce its ordering. Read snapshots, writes, and reorder share this module.

use crate::database::entities::{watchlist_items, watchlists};
use sea_orm::{
    Condition, EntityTrait, Order, QueryOrder, Select,
    sea_query::{Expr, ExprTrait, Func, Query, SimpleExpr, SubQueryStatement, WindowStatement},
};

pub use crate::database::entities::item_order_mode::ItemOrderMode;

impl ItemOrderMode {
    pub(crate) fn order_exprs(self) -> Vec<SimpleExpr> {
        let release_date_missing = Expr::case(
            Expr::col(watchlist_items::Column::ReleaseDate)
                .is_null()
                .or(Expr::col(watchlist_items::Column::ReleaseDate).eq("")),
            1,
        )
        .finally(0)
        .into();
        match self {
            Self::Release => vec![
                release_date_missing,
                Expr::col(watchlist_items::Column::ReleaseDate),
                Expr::col(watchlist_items::Column::Id),
            ],
            Self::Custom => vec![
                Expr::col(watchlist_items::Column::CustomRank).is_null(),
                Expr::col(watchlist_items::Column::CustomRank),
                release_date_missing,
                Expr::col(watchlist_items::Column::ReleaseDate),
                Expr::col(watchlist_items::Column::Id),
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

    /// Media type of the next unwatched item of the enclosing `watchlists` row.
    pub(crate) fn next_unwatched_media_type(self) -> SimpleExpr {
        match self {
            // Release order puts undated items last, so the first dated item wins.
            // Each half then walks `by_watchlist_release_date` and stops at its
            // first unwatched row instead of sorting every item in the list.
            Self::Release => {
                let release_date = || Expr::col(watchlist_items::Column::ReleaseDate);
                let date_order = || vec![release_date(), Expr::col(watchlist_items::Column::Id)];
                Func::coalesce([
                    first_unwatched_media_type(
                        Condition::all().add(release_date().gt("")),
                        date_order(),
                    ),
                    first_unwatched_media_type(
                        Condition::any()
                            .add(release_date().is_null())
                            .add(release_date().eq("")),
                        date_order(),
                    ),
                ])
                .into()
            }
            Self::Custom => first_unwatched_media_type(Condition::all(), self.order_exprs()),
        }
    }
}

fn first_unwatched_media_type(part: Condition, order: Vec<SimpleExpr>) -> SimpleExpr {
    let mut select = Query::select();
    select
        .column(watchlist_items::Column::MediaType)
        .from(watchlist_items::Entity)
        .and_where(
            Expr::col((
                watchlist_items::Entity,
                watchlist_items::Column::WatchlistId,
            ))
            .equals((watchlists::Entity, watchlists::Column::Id)),
        )
        .and_where(Expr::col(watchlist_items::Column::IsWatched).eq(false))
        .cond_where(part)
        .limit(1);
    for expr in order {
        select.order_by_expr(expr, Order::Asc);
    }
    SimpleExpr::SubQuery(None, Box::new(SubQueryStatement::SelectStatement(select)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::{DbBackend, QueryTrait};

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
}
