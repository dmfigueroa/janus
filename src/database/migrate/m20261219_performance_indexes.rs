use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const EXPRESSION_INDEXES: [&str; 4] = [
    "CREATE INDEX IF NOT EXISTS idx_watchlist_items_release_order \
     ON watchlist_items (watchlist_id, (CASE WHEN release_date IS NULL OR release_date = '' THEN 1 ELSE 0 END), release_date, id)",
    "CREATE INDEX IF NOT EXISTS idx_watchlist_items_custom_order \
     ON watchlist_items (watchlist_id, (custom_rank IS NULL), custom_rank, (CASE WHEN release_date IS NULL OR release_date = '' THEN 1 ELSE 0 END), release_date, id)",
    "CREATE INDEX IF NOT EXISTS idx_watchlist_items_watched_release \
     ON watchlist_items (watchlist_id, is_watched, (CASE WHEN release_date IS NULL OR release_date = '' THEN 1 ELSE 0 END), release_date, id, media_type)",
    "CREATE INDEX IF NOT EXISTS idx_watchlist_items_watched_custom \
     ON watchlist_items (watchlist_id, is_watched, (custom_rank IS NULL), custom_rank, (CASE WHEN release_date IS NULL OR release_date = '' THEN 1 ELSE 0 END), release_date, id, media_type)",
];

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // sea-query does not build SQLite expression indexes.
        for statement in EXPRESSION_INDEXES {
            manager
                .get_connection()
                .execute_unprepared(statement)
                .await?;
        }
        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_watchlist_items_parent")
                    .table(Alias::new("watchlist_items"))
                    .col(Alias::new("watchlist_id"))
                    .col(Alias::new("parent_id"))
                    .col(Alias::new("media_type"))
                    .col(Alias::new("source"))
                    .col(Alias::new("tmdb_id"))
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name("idx_lineup_watchlists_watchlist")
                    .table(Alias::new("lineup_watchlists"))
                    .col(Alias::new("watchlist_id"))
                    .to_owned(),
            )
            .await
    }
}
