use super::{WatchlistRecord, Watchlists, storage};
use sea_orm::{DbErr, TransactionTrait};

pub(crate) struct CountedWatchlist {
    pub watchlist: WatchlistRecord,
    pub total_items: usize,
}

impl Watchlists {
    pub(crate) async fn records(&self) -> Result<Vec<WatchlistRecord>, DbErr> {
        storage::all_watchlists(&self.0).await
    }

    pub(crate) async fn counted_records(&self) -> Result<Vec<CountedWatchlist>, DbErr> {
        let transaction = self.0.begin().await?;
        let mut headers = storage::all_watchlists(&transaction).await?;
        headers.sort_by(WatchlistRecord::compare_recency);
        let ids = headers.iter().map(|header| header.id).collect::<Vec<_>>();
        let counts = storage::counts_for(&transaction, &ids).await?;
        transaction.commit().await?;
        Ok(headers
            .into_iter()
            .map(|watchlist| {
                let total_items = counts
                    .get(&watchlist.id)
                    .map_or(0, |count| count.total_items);
                CountedWatchlist {
                    watchlist,
                    total_items,
                }
            })
            .collect())
    }
}
