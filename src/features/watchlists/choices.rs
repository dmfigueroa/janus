use super::{WatchlistRecord, Watchlists, storage};
use crate::database::entities::watchlists;
use sea_orm::{ColumnTrait, DbErr, EntityTrait, QueryFilter, TransactionTrait};

pub(crate) struct CountedWatchlist {
    pub watchlist: WatchlistRecord,
    pub total_items: i64,
}

impl Watchlists {
    pub(crate) async fn records(&self) -> Result<Vec<WatchlistRecord>, DbErr> {
        storage::all_watchlists(&self.0).await
    }

    pub(crate) async fn counted_records(&self) -> Result<Vec<CountedWatchlist>, DbErr> {
        let transaction = self.0.begin().await?;
        let mut headers = storage::all_watchlists(&transaction).await?;
        headers.sort_by(WatchlistRecord::compare_recency);
        let counts = storage::total_counts_all(&transaction).await?;
        transaction.commit().await?;
        Ok(headers
            .into_iter()
            .map(|watchlist| {
                let total_items = counts.get(&watchlist.id).copied().unwrap_or(0);
                CountedWatchlist {
                    watchlist,
                    total_items,
                }
            })
            .collect())
    }

    pub(crate) async fn counted_records_by_ids(
        &self,
        ids: &[i64],
    ) -> Result<Vec<CountedWatchlist>, DbErr> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let transaction = self.0.begin().await?;
        let headers = watchlists::Entity::find()
            .filter(watchlists::Column::Id.is_in(ids.iter().copied()))
            .all(&transaction)
            .await?;
        let found_ids = headers.iter().map(|header| header.id).collect::<Vec<_>>();
        let counts = storage::total_counts_for(&transaction, &found_ids).await?;
        transaction.commit().await?;
        Ok(headers
            .into_iter()
            .map(|watchlist| {
                let total_items = counts.get(&watchlist.id).copied().unwrap_or(0);
                CountedWatchlist {
                    watchlist,
                    total_items,
                }
            })
            .collect())
    }

    pub(crate) async fn counted_records_for_move(
        &self,
        exclude_id: i64,
        lowercase_needle: &str,
    ) -> Result<Vec<CountedWatchlist>, DbErr> {
        let transaction = self.0.begin().await?;
        let mut headers: Vec<WatchlistRecord> = storage::all_watchlists(&transaction)
            .await?
            .into_iter()
            .filter(|watchlist| {
                watchlist.id != exclude_id
                    && (lowercase_needle.is_empty()
                        || watchlist.name.to_lowercase().contains(lowercase_needle))
            })
            .collect();
        headers.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| right.id.cmp(&left.id))
        });
        let ids = headers.iter().map(|header| header.id).collect::<Vec<_>>();
        let counts = storage::total_counts_for(&transaction, &ids).await?;
        transaction.commit().await?;
        Ok(headers
            .into_iter()
            .map(|watchlist| {
                let total_items = counts.get(&watchlist.id).copied().unwrap_or(0);
                CountedWatchlist {
                    watchlist,
                    total_items,
                }
            })
            .collect())
    }
}
