use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let mut column = ColumnDef::new(Alias::new("rotation_entry_position"));
        column.text().check(
            SimpleExpr::from(
                Func::cust("typeof").arg(Expr::col(Alias::new("rotation_entry_position"))),
            )
            .is_in(["text", "null"]),
        );
        manager
            .alter_table(
                Table::alter()
                    .table(Alias::new("watchlists"))
                    .add_column(&mut column)
                    .to_owned(),
            )
            .await
    }
}
