mod catalog;

use sea_orm::{
    ActiveModelTrait, DatabaseConnection, DbErr, EntityTrait, PaginatorTrait, Set, TransactionTrait,
};

use crate::database::entities::{item_order_mode::ItemOrderMode, watchlist_items, watchlists};
use crate::features::watchlists::storage::{immediate, read_next_rotation_position};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SeedOutcome {
    Skipped { existing_watchlists: u64 },
    Seeded(Vec<SeededWatchlist>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeededWatchlist {
    pub id: i64,
    pub name: &'static str,
    pub item_count: usize,
}

pub async fn seed_preview(database: &DatabaseConnection) -> Result<SeedOutcome, DbErr> {
    let transaction = database.begin_with_options(immediate()).await?;
    let existing_watchlists = watchlists::Entity::find().count(&transaction).await?;
    if existing_watchlists > 0 {
        transaction.rollback().await?;
        return Ok(SeedOutcome::Skipped {
            existing_watchlists,
        });
    }

    let mut seeded = Vec::with_capacity(catalog::DEMO_WATCHLISTS.len());
    for watchlist in catalog::DEMO_WATCHLISTS {
        let position = read_next_rotation_position(&transaction).await?;
        let inserted = watchlists::ActiveModel {
            name: Set(watchlist.name.to_owned()),
            description: Set(Some(watchlist.description.to_owned())),
            item_order_mode: Set(watchlist.item_order_mode),
            last_watched_at: Set(Some(position.clone())),
            rotation_entry_position: Set(Some(position)),
            paused_at: Set(None),
            ..Default::default()
        }
        .insert(&transaction)
        .await?;

        if !watchlist.items.is_empty() {
            let models = watchlist.items.iter().enumerate().map(|(index, item)| {
                let custom_rank = match watchlist.item_order_mode {
                    ItemOrderMode::Custom => Some((index + 1) as i64),
                    ItemOrderMode::Release => None,
                };
                item.to_active_model(inserted.id, custom_rank)
            });
            watchlist_items::Entity::insert_many(models)
                .exec_without_returning(&transaction)
                .await?;
        }

        seeded.push(SeededWatchlist {
            id: inserted.id,
            name: watchlist.name,
            item_count: watchlist.items.len(),
        });
    }

    transaction.commit().await?;
    Ok(SeedOutcome::Seeded(seeded))
}
