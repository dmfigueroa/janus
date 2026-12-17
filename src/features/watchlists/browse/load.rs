use std::collections::HashMap;

use sea_orm::{ConnectionTrait, DbErr, TransactionTrait};

use super::super::storage::{self, ItemCounts};
use super::super::{
    WatchlistLifecycle, WatchlistRecord, WatchlistSummary, Watchlists, summaries_by_ids,
};
use super::plan;
use super::{BrowseCard, BrowseError, BrowseFilters, BrowseView, browse_card};

#[derive(Debug)]
pub(crate) enum BrowseLoadError {
    InvalidCursor,
    Database(DbErr),
}

impl From<DbErr> for BrowseLoadError {
    fn from(error: DbErr) -> Self {
        Self::Database(error)
    }
}

impl From<BrowseError> for BrowseLoadError {
    fn from(error: BrowseError) -> Self {
        match error {
            BrowseError::InvalidCursor => Self::InvalidCursor,
        }
    }
}

impl BrowseView {
    pub(crate) async fn load(
        lists: &Watchlists,
        filters: &BrowseFilters,
    ) -> Result<Self, BrowseLoadError> {
        let transaction = lists.0.begin().await?;
        let (headers, counts) = headers_with_counts(&transaction).await?;
        let planned = plan::from_records(&headers, &counts, filters)?;
        let summaries = hydrate_page(&transaction, &planned.card_ids).await?;
        transaction.commit().await?;
        Ok(planned.finish(&summaries))
    }

    pub(crate) async fn load_section(
        lists: &Watchlists,
        section_key: &str,
    ) -> Result<Option<Vec<BrowseCard>>, DbErr> {
        let Some(lifecycle) = WatchlistLifecycle::from_section_key(section_key) else {
            return Ok(None);
        };
        let transaction = lists.0.begin().await?;
        let (headers, counts) = headers_with_counts(&transaction).await?;
        let mut matched = headers
            .into_iter()
            .filter(|header| row_lifecycle(header, &counts) == lifecycle)
            .collect::<Vec<_>>();
        matched.sort_by(WatchlistRecord::compare_recency);
        let matched_ids = matched.iter().map(|header| header.id).collect::<Vec<_>>();
        let summaries = hydrate_page(&transaction, &matched_ids).await?;
        transaction.commit().await?;
        Ok(Some(
            summaries
                .iter()
                .map(|summary| browse_card(summary, "", ""))
                .collect(),
        ))
    }
}

fn row_lifecycle(
    header: &WatchlistRecord,
    counts: &HashMap<i64, ItemCounts>,
) -> WatchlistLifecycle {
    let item_counts = counts.get(&header.id).copied().unwrap_or_default();
    WatchlistLifecycle::classify(
        item_counts.total_items,
        item_counts.watched_items,
        header.is_paused(),
    )
}

async fn headers_with_counts(
    database: &impl ConnectionTrait,
) -> Result<(Vec<WatchlistRecord>, HashMap<i64, ItemCounts>), DbErr> {
    let headers = storage::all_watchlists(database).await?;
    let header_ids = headers.iter().map(|header| header.id).collect::<Vec<_>>();
    let counts = storage::counts_for(database, &header_ids).await?;
    Ok((headers, counts))
}

async fn hydrate_page(
    database: &impl ConnectionTrait,
    card_ids: &[i64],
) -> Result<Vec<WatchlistSummary>, DbErr> {
    if card_ids.is_empty() {
        Ok(Vec::new())
    } else {
        summaries_by_ids(database, card_ids).await
    }
}
