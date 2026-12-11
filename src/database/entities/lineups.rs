use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(table_name = "lineups")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub kind: super::lineup_kind::LineupKind,
    pub system_key: Option<super::system_lineup_key::SystemLineupKey>,
    pub name: String,
    pub enabled: bool,
    pub rank: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
