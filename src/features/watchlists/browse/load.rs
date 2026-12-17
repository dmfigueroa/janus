use sea_orm::{ConnectionTrait, DbBackend, DbErr, Statement, TransactionTrait};

use super::super::storage;
use super::super::{WatchlistLifecycle, Watchlists, hydrate, summaries_by_ids};
use super::plan::{self, HomeCensus};
use super::{BrowseCard, BrowseError, BrowseFilters, BrowseView, PAGE_SIZE, decode, encode};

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
        let headers = storage::all_watchlists(&transaction).await?;
        let header_ids = headers.iter().map(|header| header.id).collect::<Vec<_>>();
        let counts = storage::counts_for(&transaction, &header_ids).await?;
        let matched = headers
            .into_iter()
            .filter(|header| {
                let item_counts = counts.get(&header.id).copied().unwrap_or_default();
                WatchlistLifecycle::classify(
                    item_counts.total_items,
                    item_counts.watched_items,
                    header.is_paused(),
                ) == lifecycle
            })
            .collect::<Vec<_>>();
        let matched_ids = matched.iter().map(|header| header.id).collect::<Vec<_>>();
        let summaries = hydrate(&transaction, matched, &matched_ids).await?;
        transaction.commit().await?;
        Ok(Self::section_cards(&summaries, section_key))
    }
}

async fn load_home(
    lists: &Watchlists,
    filters: &BrowseFilters,
) -> Result<BrowseView, BrowseLoadError> {
    let offset = match filters.cursor.as_deref() {
        Some(cursor) => decode(cursor, None)?,
        None => 0,
    };
    let transaction = lists.0.begin().await?;
    let (census, card_ids) = home_page_rows(&transaction, offset).await?;
    let summaries = if card_ids.is_empty() {
        Vec::new()
    } else {
        summaries_by_ids(&transaction, &card_ids).await?
    };
    transaction.commit().await?;
    let next = offset.saturating_add(PAGE_SIZE);
    let next_cursor = (next < census.rotation)
        .then(|| encode(next, &None))
        .transpose()?;
    let cursor = filters.cursor.clone().unwrap_or_default();
    Ok(plan::home_page(census, card_ids, cursor, next_cursor).finish(&summaries))
}

async fn load_search(
    lists: &Watchlists,
    filters: &BrowseFilters,
) -> Result<BrowseView, BrowseLoadError> {
    let transaction = lists.0.begin().await?;
    let headers = storage::all_watchlists(&transaction).await?;
    let header_ids = headers.iter().map(|header| header.id).collect::<Vec<_>>();
    let counts = storage::counts_for(&transaction, &header_ids).await?;
    let planned = plan::from_records(&headers, &counts, filters)?;
    let summaries = if planned.card_ids.is_empty() {
        Vec::new()
    } else {
        summaries_by_ids(&transaction, &planned.card_ids).await?
    };
    transaction.commit().await?;
    Ok(planned.finish(&summaries))
}

// `MATERIALIZED` classifies every list once. Grouping matches
// `WatchlistLifecycle::classify`. Both `ORDER BY` clauses match
// `WatchlistRecord::compare_recency` (missing `last_watched_at` first).
// `ON 1` keeps the census row when the rotation page is empty.
// The outer sort is required: a join does not keep the subquery's row order.
const HOME_PAGE_SQL: &str = "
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
        CASE
            WHEN COALESCE(counts.total_items, 0) = 0 THEN 'empty'
            WHEN COALESCE(counts.watched_items, 0) = counts.total_items THEN 'completed'
            WHEN w.paused_at IS NOT NULL THEN 'paused'
            ELSE 'rotation'
        END AS lifecycle
    FROM watchlists AS w
    LEFT JOIN counts ON counts.id = w.id
),
census AS (
    SELECT COUNT(*) AS watchlists,
           COALESCE(SUM(total_items), 0) AS items,
           COALESCE(SUM(lifecycle = 'rotation'), 0) AS rotation,
           COALESCE(SUM(lifecycle = 'completed'), 0) AS completed,
           COALESCE(SUM(lifecycle = 'empty'), 0) AS empty,
           COALESCE(SUM(lifecycle = 'paused'), 0) AS paused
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
    WHERE lifecycle = 'rotation'
    ORDER BY last_watched_at, created_at, id
    LIMIT ? OFFSET ?
) AS page ON 1
ORDER BY page.last_watched_at, page.created_at, page.id
";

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
            HOME_PAGE_SQL,
            [limit.into(), offset.into()],
        ))
        .await?;
    let header = rows
        .first()
        .ok_or_else(|| DbErr::Custom("Watchlist home page returned no row".into()))?;
    let mut card_ids = Vec::new();
    for row in &rows {
        if let Some(id) = row.try_get_by_index::<Option<i64>>(6)? {
            card_ids.push(id);
        }
    }
    Ok((
        HomeCensus {
            watchlists: count_at(header, 0)?,
            items: header.try_get_by_index(1)?,
            rotation: count_at(header, 2)?,
            completed: count_at(header, 3)?,
            empty: count_at(header, 4)?,
            paused: count_at(header, 5)?,
        },
        card_ids,
    ))
}

fn count_at(row: &sea_orm::QueryResult, index: usize) -> Result<usize, DbErr> {
    let value = row.try_get_by_index::<i64>(index)?;
    usize::try_from(value).map_err(|_| DbErr::Custom("Watchlist count does not fit".into()))
}
