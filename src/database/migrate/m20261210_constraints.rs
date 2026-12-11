use super::constrained_tables::{self as tables, replacement};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        rebuild(manager).await.map_err(|error| {
            DbErr::Custom(format!(
                "Invalid stored database values or constraint migration failure: {error}"
            ))
        })
    }
}

async fn rebuild(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    let connection = manager.get_connection();
    let sequences = connection
        .query_all(
            &Query::select()
                .columns([Alias::new("name"), Alias::new("seq")])
                .from(Alias::new("sqlite_sequence"))
                .to_owned(),
        )
        .await?;
    let schemas = [
        tables::watchlists(),
        tables::lineups(),
        tables::items(),
        tables::memberships(),
    ];
    for table in &schemas {
        manager.create_table(table.clone()).await?;
    }
    authors_triggers(manager).await?;
    for (name, schema) in tables::TABLES.into_iter().zip(&schemas) {
        copy(manager, name, schema).await?;
    }
    for name in tables::TABLES.into_iter().rev() {
        manager
            .drop_table(Table::drop().table(Alias::new(name)).to_owned())
            .await?;
    }
    for name in tables::TABLES {
        manager
            .rename_table(
                Table::rename()
                    .table(replacement(name), Alias::new(name))
                    .to_owned(),
            )
            .await?;
    }
    for sequence in sequences {
        let name: String = sequence.try_get("", "name")?;
        let value: i64 = sequence.try_get("", "seq")?;
        if tables::TABLES.contains(&name.as_str()) {
            connection
                .execute(
                    &Query::update()
                        .table(Alias::new("sqlite_sequence"))
                        .value(Alias::new("seq"), value)
                        .and_where(Expr::col(Alias::new("name")).eq(name))
                        .to_owned(),
                )
                .await?;
        }
    }
    for index in tables::indexes() {
        manager.create_index(index).await?;
    }
    Ok(())
}

async fn copy(
    manager: &SchemaManager<'_>,
    name: &str,
    schema: &TableCreateStatement,
) -> Result<(), DbErr> {
    let columns: Vec<_> = schema
        .get_columns()
        .iter()
        .map(|column| Alias::new(column.get_column_name()))
        .collect();
    manager
        .get_connection()
        .execute(
            &Query::insert()
                .into_table(replacement(name))
                .columns(columns.clone())
                .select_from(
                    Query::select()
                        .columns(columns)
                        .from(Alias::new(name))
                        .to_owned(),
                )
                .map_err(|error| DbErr::Custom(error.to_string()))?
                .to_owned(),
        )
        .await?;
    Ok(())
}

/// SQLite CHECK constraints forbid subqueries, and sea-query has no trigger builder.
async fn authors_triggers(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    for operation in ["INSERT", "UPDATE"] {
        manager.get_connection().execute_unprepared(&format!(
            "CREATE TRIGGER authors_strings_{operation} BEFORE {operation} ON constrained_watchlist_items
             WHEN NEW.authors IS NOT NULL AND CASE WHEN json_valid(NEW.authors)
             THEN json_type(NEW.authors) != 'array' OR EXISTS
             (SELECT 1 FROM json_each(NEW.authors) WHERE type != 'text') ELSE 1 END
             BEGIN SELECT RAISE(ABORT, 'authors must be a JSON array of strings'); END"
        )).await?;
    }
    Ok(())
}
