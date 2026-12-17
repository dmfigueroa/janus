//! Feature-owned watchlist read snapshots.
//!
//! Typed watchlist records, stored items and their consistent detail snapshot
//! are composed here from private SQLite mechanics and derived summary rules.
//! Web and MCP adapters consume these types rather than coordinating queries.

use axum::http::HeaderValue;
use sea_orm::{ConnectionTrait, DbErr, TransactionTrait};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt::Write as _;

use super::ItemOrderMode;
use super::Watchlists;
use super::storage;
use super::summary::{self, SummarySelection, WatchlistSummary};

pub use crate::database::entities::{
    watchlist_items::Model as WatchlistItem, watchlists::Model as WatchlistRecord,
};

impl WatchlistRecord {
    pub(crate) fn compare_recency(&self, other: &Self) -> std::cmp::Ordering {
        self.last_watched_at
            .cmp(&other.last_watched_at)
            .then_with(|| self.created_at.cmp(&other.created_at))
            .then_with(|| self.id.cmp(&other.id))
    }

    /// Whether this watchlist is currently paused.
    pub fn is_paused(&self) -> bool {
        self.paused_at.is_some()
    }
}

impl WatchlistItem {
    /// Whether this item is still waiting to be watched.
    pub fn is_unwatched(&self) -> bool {
        !self.is_watched
    }

    /// Matches the item's title, parent title or episode against a lowercase query.
    pub fn matches_text(&self, lowercase_query: &str) -> bool {
        [self.title.as_str()]
            .into_iter()
            .chain(self.parent_title.as_deref())
            .chain(self.episode.as_deref())
            .any(|value| value.to_ascii_lowercase().contains(lowercase_query))
    }

    /// The parent identity and title, falling back to the item's own identity.
    pub fn group_title(&self) -> (&str, &str) {
        let id = self.parent_id.as_deref().unwrap_or(&self.tmdb_id);
        let title = self.parent_title.as_deref().unwrap_or(&self.title);
        (id, title)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WatchlistSnapshot {
    pub watchlist: WatchlistSummary,
    pub items: Vec<WatchlistItem>,
}

/// A consistent watchlist snapshot: summary, ordered items and order token.
#[derive(Clone, Debug, PartialEq)]
pub struct WatchlistDetail {
    pub watchlist: WatchlistSummary,
    pub items: Vec<WatchlistItem>,
    pub order_token: String,
}

pub(crate) enum ConditionalSnapshot {
    NotModified {
        etag: String,
    },
    Snapshot {
        snapshot: Box<WatchlistSnapshot>,
        etag: String,
    },
}

pub(crate) struct FocusSnapshot {
    pub watchlist_id: i64,
    pub custom_order: bool,
    pub requested: Option<WatchlistItem>,
    pub previous: Option<WatchlistItem>,
    pub default_focused: Option<WatchlistItem>,
}

impl Watchlists {
    /// Reads one watchlist and its ordered items in a single transaction without
    /// computing an MCP order token.
    ///
    /// # Errors
    ///
    /// Returns [`DbErr`] when the database read or stored-value decoding fails.
    pub async fn snapshot(&self, id: i64) -> Result<Option<WatchlistSnapshot>, DbErr> {
        let transaction = self.0.begin().await?;
        let Some(watchlist) = storage::watchlist(&transaction, id).await? else {
            return Ok(None);
        };
        let mode = watchlist.item_order_mode;
        let items = storage::items(&transaction, id, mode, None).await?;
        transaction.commit().await?;
        let stats = summary::stats_from_items(&items);
        Ok(Some(WatchlistSnapshot {
            watchlist: WatchlistSummary { watchlist, stats },
            items,
        }))
    }

    /// Reads one watchlist, its items in stored order and its order token from
    /// a single transaction.
    ///
    /// # Errors
    ///
    /// Returns [`DbErr`] when the database read or stored-value decoding fails.
    pub async fn detail(&self, id: i64) -> Result<Option<WatchlistDetail>, DbErr> {
        let Some(snapshot) = self.snapshot(id).await? else {
            return Ok(None);
        };
        let mode = snapshot.watchlist.watchlist.item_order_mode;
        let order_token = order_token(id, mode, &snapshot.items);
        Ok(Some(WatchlistDetail {
            watchlist: snapshot.watchlist,
            items: snapshot.items,
            order_token,
        }))
    }

    /// # Errors
    ///
    /// Returns [`DbErr`] when the database read or stored-value decoding fails.
    pub async fn summary(&self, id: i64) -> Result<Option<WatchlistSummary>, DbErr> {
        let transaction = self.0.begin().await?;
        let Some(header) = storage::watchlist(&transaction, id).await? else {
            return Ok(None);
        };
        let summaries = hydrate(&transaction, vec![header], &[id]).await?;
        transaction.commit().await?;
        Ok(summaries.into_iter().next())
    }

    /// Checks a revision-based ETag before loading all items, keeping the full read
    /// inside the same SQLite snapshot transaction on a cache miss.
    pub(crate) async fn detail_if_modified(
        &self,
        id: i64,
        if_none_match: Option<&HeaderValue>,
        initial_rows: Option<u64>,
        etag_for: impl FnOnce(&WatchlistRecord, storage::ItemCounts, i64) -> String,
    ) -> Result<Option<ConditionalSnapshot>, DbErr> {
        let transaction = self.0.begin().await?;
        let Some(watchlist) = storage::watchlist(&transaction, id).await? else {
            return Ok(None);
        };
        let counts = storage::counts_for(&transaction, &[id])
            .await?
            .remove(&id)
            .unwrap_or_default();
        let revision = storage::revision(&transaction, id).await?;
        let etag = etag_for(&watchlist, counts, revision);
        if crate::http::if_none_match_matches(if_none_match, &etag) {
            transaction.commit().await?;
            return Ok(Some(ConditionalSnapshot::NotModified { etag }));
        }
        let read_limit = initial_rows.map(|rows| rows + counts.watched_items as u64 + 1);
        let items = storage::items(&transaction, id, watchlist.item_order_mode, read_limit).await?;
        transaction.commit().await?;
        let next = items.iter().find(|item| item.is_unwatched()).cloned();
        let stats = summary::build_stats(
            counts.total_items,
            counts.watched_items,
            SummarySelection::new(next, items.first()),
        );
        Ok(Some(ConditionalSnapshot::Snapshot {
            snapshot: Box::new(WatchlistSnapshot {
                watchlist: WatchlistSummary { watchlist, stats },
                items,
            }),
            etag,
        }))
    }

    pub(crate) async fn focus_snapshot(
        &self,
        watchlist_id: i64,
        item_id: i64,
        previous_focus: Option<i64>,
        normalized_query: &str,
        unwatched_only: bool,
    ) -> Result<Option<FocusSnapshot>, DbErr> {
        let transaction = self.0.begin().await?;
        let Some(mode) = storage::item_order_mode(&transaction, watchlist_id).await? else {
            return Ok(None);
        };
        let mut ids = Vec::with_capacity(2);
        ids.push(item_id);
        if let Some(previous_id) = previous_focus
            && previous_id != item_id
        {
            ids.push(previous_id);
        }
        let fetched = storage::items_by_ids(&transaction, watchlist_id, &ids).await?;
        let requested = fetched
            .iter()
            .find(|item| item.id == item_id && item.matches_text(normalized_query))
            .cloned();
        let previous = previous_focus.and_then(|previous_id| {
            fetched
                .iter()
                .find(|item| item.id == previous_id && item.matches_text(normalized_query))
                .cloned()
        });
        let needs_default = previous_focus.is_none()
            || requested.is_none()
            || requested.as_ref().is_some_and(WatchlistItem::is_unwatched);
        let default_focused = if needs_default {
            storage::default_focused_item(
                &transaction,
                watchlist_id,
                mode,
                normalized_query,
                unwatched_only,
            )
            .await?
        } else {
            None
        };
        transaction.commit().await?;
        Ok(Some(FocusSnapshot {
            watchlist_id,
            custom_order: mode == ItemOrderMode::Custom,
            requested,
            previous,
            default_focused,
        }))
    }

    /// Reads one watchlist row without loading its items or statistics.
    ///
    /// # Errors
    ///
    /// Returns [`DbErr`] when the database read or stored-value decoding fails.
    pub async fn record(&self, id: i64) -> Result<Option<WatchlistRecord>, DbErr> {
        storage::watchlist(&self.0, id).await
    }

    /// Reads one stored item belonging to a specific watchlist.
    ///
    /// # Errors
    ///
    /// Returns [`DbErr`] when the database read or stored-value decoding fails.
    pub async fn item(
        &self,
        watchlist_id: i64,
        item_id: i64,
    ) -> Result<Option<WatchlistItem>, DbErr> {
        storage::item_in_watchlist(&self.0, watchlist_id, item_id).await
    }

    /// Reads every watchlist summary in one consistent snapshot.
    ///
    /// # Errors
    ///
    /// Returns [`DbErr`] when a database read or stored-value decoding fails.
    pub async fn all_summaries(&self) -> Result<Vec<WatchlistSummary>, DbErr> {
        let (summaries, ()) = self
            .summaries_for(|headers| {
                let ids = headers.iter().map(|header| header.id).collect();
                (ids, ())
            })
            .await?;
        Ok(summaries)
    }

    /// `select` receives every stored watchlist header, applies the caller's
    /// selection policy and returns the chosen identifiers in result order
    /// alongside a caller-owned value. Headers, counts and cover selections for
    /// those identifiers are then read inside one transaction, so a page never
    /// mixes states from different writes. Identifiers absent from the read
    /// headers are skipped.
    ///
    /// # Errors
    ///
    /// Returns [`DbErr`] when a database read or stored-value decoding fails.
    pub(super) async fn summaries_for<T, F>(
        &self,
        select: F,
    ) -> Result<(Vec<WatchlistSummary>, T), DbErr>
    where
        F: FnOnce(&[WatchlistRecord]) -> (Vec<i64>, T),
    {
        let transaction = self.0.begin().await?;
        let headers = storage::all_watchlists(&transaction).await?;
        let (ids, selected) = select(&headers);
        let summaries = hydrate(&transaction, headers, &ids).await?;
        transaction.commit().await?;
        Ok((summaries, selected))
    }
}

pub(crate) async fn all_summaries_in<C: ConnectionTrait>(
    database: &C,
) -> Result<Vec<WatchlistSummary>, DbErr> {
    let headers = storage::all_watchlists(database).await?;
    let ids = headers.iter().map(|header| header.id).collect::<Vec<_>>();
    hydrate(database, headers, &ids).await
}

pub(crate) async fn summaries_by_ids<C: ConnectionTrait>(
    database: &C,
    ids: &[i64],
) -> Result<Vec<WatchlistSummary>, DbErr> {
    let headers = storage::watchlists_by_ids(database, ids).await?;
    hydrate(database, headers, ids).await
}

/// One cover selection per order mode; identifiers absent from `headers` are
/// skipped.
pub(crate) async fn hydrate<C: ConnectionTrait>(
    database: &C,
    headers: Vec<WatchlistRecord>,
    ids: &[i64],
) -> Result<Vec<WatchlistSummary>, DbErr> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut headers_by_id = headers
        .into_iter()
        .map(|header| (header.id, header))
        .collect::<HashMap<_, _>>();
    let counts = storage::counts_for(database, ids).await?;
    let mut selections = HashMap::new();
    for mode in [ItemOrderMode::Release, ItemOrderMode::Custom] {
        let mode_ids = ids
            .iter()
            .filter(|id| {
                headers_by_id
                    .get(id)
                    .is_some_and(|header| header.item_order_mode == mode)
            })
            .copied()
            .collect::<Vec<_>>();
        selections.extend(storage::summary_selections(database, &mode_ids, mode).await?);
    }
    Ok(ids
        .iter()
        .filter_map(|id| {
            let header = headers_by_id.remove(id)?;
            let counts = counts.get(id).copied().unwrap_or(storage::ItemCounts {
                total_items: 0,
                watched_items: 0,
            });
            let selection = selections
                .remove(id)
                .map(SummarySelection::from_selected_item);
            Some(WatchlistSummary {
                watchlist: header,
                stats: summary::build_stats(
                    counts.total_items,
                    counts.watched_items,
                    selection.unwrap_or_else(|| SummarySelection::new(None, None)),
                ),
            })
        })
        .collect())
}

fn order_token(id: i64, mode: ItemOrderMode, items: &[WatchlistItem]) -> String {
    let mut hasher = Sha256::new();
    let mut buffer = String::with_capacity(32);
    let _ = write!(buffer, "{id}:{}:", mode.as_str());
    hasher.update(buffer.as_bytes());
    for (index, item) in items.iter().enumerate() {
        buffer.clear();
        if index > 0 {
            buffer.push(',');
        }
        let _ = write!(buffer, "{}", item.id);
        hasher.update(buffer.as_bytes());
    }
    format!("sha256:{:x}", hasher.finalize())
}
