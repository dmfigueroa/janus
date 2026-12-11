use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(table_name = "lineup_watchlists")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub lineup_id: i64,
    #[sea_orm(primary_key, auto_increment = false)]
    pub watchlist_id: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
