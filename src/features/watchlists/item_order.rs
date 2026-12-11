//! Stored watchlist item order: the persisted order mode and the query expressions
//! that reproduce its ordering. Read snapshots, writes, and reorder share this module.

use crate::database::entities::watchlist_items;
use sea_orm::{
    EntityTrait, Order, QueryOrder, Select,
    sea_query::{Expr, ExprTrait, SimpleExpr, WindowStatement},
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
