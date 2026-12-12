use super::constrained_tables::typed;
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Alias::new("watchlists"))
                    .add_column(
                        ColumnDef::new(Alias::new("rotation_entry_position"))
                            .text()
                            .check(typed("rotation_entry_position", &["text", "null"])),
                    )
                    .to_owned(),
            )
            .await
    }
}
