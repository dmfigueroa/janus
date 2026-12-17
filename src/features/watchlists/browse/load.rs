use std::collections::HashMap;

use sea_orm::{ConnectionTrait, DbBackend, DbErr, Statement, TransactionTrait};

use super::super::storage::{self, ItemCounts};
use super::super::{
    WatchlistLifecycle, WatchlistRecord, WatchlistSummary, Watchlists, summaries_by_ids,
};
use super::plan::{self, HomeCensus};
use super::{
    BrowseCard, BrowseError, BrowseFilters, BrowseView, PAGE_SIZE, browse_card, decode, encode,
};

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
        if filters.query.trim().is_empty() {
            load_home(lists, filters).await
        } else {
            load_search(lists, filters).await
        }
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

async fn load_home(
    lists: &Watchlists,
    filters: &BrowseFilters,
) -> Result<BrowseView, BrowseLoadError> {
    let offset = cursor_offset(filters.cursor.as_deref(), None)?;
    let transaction = lists.0.begin().await?;
    let (census, card_ids) = home_page_rows(&transaction, offset).await?;
    let summaries = hydrate_page(&transaction, &card_ids).await?;
    transaction.commit().await?;
    let next_cursor = next_home_cursor(offset, census.rotation)?;
    Ok(plan::home_page(
        census,
        card_ids,
        filters.cursor.clone().unwrap_or_default(),
        next_cursor,
    )
    .finish(&summaries))
}

async fn load_search(
    lists: &Watchlists,
    filters: &BrowseFilters,
) -> Result<BrowseView, BrowseLoadError> {
    let transaction = lists.0.begin().await?;
    let (headers, counts) = headers_with_counts(&transaction).await?;
    let planned = plan::from_records(&headers, &counts, filters)?;
    let summaries = hydrate_page(&transaction, &planned.card_ids).await?;
    transaction.commit().await?;
    Ok(planned.finish(&summaries))
}

fn cursor_offset(cursor: Option<&str>, search: Option<&str>) -> Result<usize, BrowseError> {
    match cursor {
        Some(cursor) => decode(cursor, search),
        None => Ok(0),
    }
}

fn next_home_cursor(offset: usize, rotation: usize) -> Result<Option<String>, BrowseError> {
    let next = offset.saturating_add(PAGE_SIZE);
    (next < rotation).then(|| encode(next, &None)).transpose()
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

// `MATERIALIZED` classifies every list once. Without it SQLite inlines
// `classified` and scans watchlists twice. The outer sort is required: a
// join does not keep the subquery's row order.
fn home_page_sql() -> String {
    format!(
        "
WITH counts AS MATERIALIZED (
    SELECT watchlist_id AS id,
           COUNT(*) AS total_items,
           SUM(is_watched) AS watched_items
    FROM watchlist_items
    GROUP BY watchlist_id
),
classified AS MATERIALIZED (
    SELECT
        w.id,
        w.created_at,
        w.last_watched_at,
        COALESCE(counts.total_items, 0) AS total_items,
        {classify} AS lifecycle
    FROM watchlists AS w
    LEFT JOIN counts ON counts.id = w.id
),
census AS (
    SELECT COUNT(*) AS watchlists,
           COALESCE(SUM(total_items), 0) AS items,
           COALESCE(SUM(lifecycle = '{rotation}'), 0) AS rotation,
           COALESCE(SUM(lifecycle = '{completed}'), 0) AS completed,
           COALESCE(SUM(lifecycle = '{empty}'), 0) AS empty,
           COALESCE(SUM(lifecycle = '{paused}'), 0) AS paused
    FROM classified
)
SELECT census.watchlists,
       census.items,
       census.rotation,
       census.completed,
       census.empty,
       census.paused,
       page.id
FROM census
LEFT JOIN (
    SELECT id, last_watched_at, created_at
    FROM classified
    WHERE lifecycle = '{rotation}'
    ORDER BY last_watched_at, created_at, id
    LIMIT ? OFFSET ?
) AS page ON 1
ORDER BY page.last_watched_at, page.created_at, page.id
",
        classify = WatchlistLifecycle::classify_sql(),
        rotation = WatchlistLifecycle::ROTATION,
        completed = WatchlistLifecycle::COMPLETED,
        empty = WatchlistLifecycle::EMPTY,
        paused = WatchlistLifecycle::PAUSED,
    )
}

const CENSUS_WATCHLISTS: usize = 0;
const CENSUS_ITEMS: usize = 1;
const CENSUS_ROTATION: usize = 2;
const CENSUS_COMPLETED: usize = 3;
const CENSUS_EMPTY: usize = 4;
const CENSUS_PAUSED: usize = 5;
const PAGE_ID: usize = 6;

async fn home_page_rows(
    database: &impl ConnectionTrait,
    offset: usize,
) -> Result<(HomeCensus, Vec<i64>), DbErr> {
    let offset = i64::try_from(offset).unwrap_or(i64::MAX);
    let limit = i64::try_from(PAGE_SIZE)
        .map_err(|_| DbErr::Custom("Watchlist page size does not fit".into()))?;
    let rows = database
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            home_page_sql(),
            [limit.into(), offset.into()],
        ))
        .await?;
    let header = rows
        .first()
        .ok_or_else(|| DbErr::Custom("Watchlist home page returned no row".into()))?;
    let mut card_ids = Vec::new();
    for row in &rows {
        if let Some(id) = row.try_get_by_index::<Option<i64>>(PAGE_ID)? {
            card_ids.push(id);
        }
    }
    Ok((
        HomeCensus {
            watchlists: count_at(header, CENSUS_WATCHLISTS)?,
            items: header.try_get_by_index(CENSUS_ITEMS)?,
            rotation: count_at(header, CENSUS_ROTATION)?,
            completed: count_at(header, CENSUS_COMPLETED)?,
            empty: count_at(header, CENSUS_EMPTY)?,
            paused: count_at(header, CENSUS_PAUSED)?,
        },
        card_ids,
    ))
}

fn count_at(row: &sea_orm::QueryResult, index: usize) -> Result<usize, DbErr> {
    let value = row.try_get_by_index::<i64>(index)?;
    usize::try_from(value).map_err(|_| DbErr::Custom("Watchlist count does not fit".into()))
}
