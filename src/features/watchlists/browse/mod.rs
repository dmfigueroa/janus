mod card;
mod plan;

pub(crate) use card::{
    lineup_card, mark_priority_covers, next_item_label, next_item_with_parent_label,
};

use super::format::format_count;
use super::snapshot::hydrate_with_counts;
use super::storage::{self, ItemCounts};
use super::{
    WatchlistLifecycle, WatchlistRecord, WatchlistSummary, WatchlistSurface, Watchlists,
    compare_recency,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use card::{CardContext, card};
use sea_orm::{ConnectionTrait, DbErr, TransactionTrait};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub(super) const PAGE_SIZE: usize = 50;
pub(super) const MAX_LOADED_WATERMARK: usize = 2_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BrowseFilters {
    pub query: String,
    pub cursor: Option<String>,
    pub loaded: Option<usize>,
    pub append: bool,
}

#[derive(Debug)]
pub enum BrowseError {
    InvalidCursor,
}

impl std::fmt::Display for BrowseError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Invalid watchlist cursor.")
    }
}

impl std::error::Error for BrowseError {}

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
    fn from(BrowseError::InvalidCursor: BrowseError) -> Self {
        Self::InvalidCursor
    }
}

#[derive(Debug, Serialize)]
pub struct BrowseSection {
    pub title: Option<&'static str>,
    #[serde(skip_serializing)]
    pub key: &'static str,
    pub collapsible: bool,
    pub create_tile: bool,
    pub card_count: usize,
    pub cards: Vec<BrowseCard>,
}

impl BrowseSection {
    pub fn count_label(&self) -> String {
        format_count(self.card_count)
    }
}

#[derive(Debug, Serialize)]
pub struct BrowseCard {
    pub id: i64,
    pub name: String,
    pub watched: i64,
    pub total: i64,
    pub progress: u64,
    pub complete: bool,
    pub show_progress: bool,
    pub cover: String,
    pub cover_is_episode: bool,
    #[serde(skip_serializing)]
    pub priority_cover: bool,
    pub next_label: Option<String>,
    pub paused_since: Option<String>,
    #[serde(skip_serializing)]
    pub paused_at_iso: Option<String>,
    pub surface: WatchlistSurface,
    pub target: &'static str,
    pub menu_id: String,
    pub lineup_id: String,
    pub query: String,
    pub cursor: String,
    pub next_item_id: Option<i64>,
    pub next_title: String,
    pub can_skip: bool,
    pub can_rotate: bool,
    pub paused: bool,
    pub up_next: bool,
    pub featured_title: String,
    pub featured_subtitle: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowseMode {
    Home,
    Search,
}

impl BrowseMode {
    pub const fn is_search(self) -> bool {
        matches!(self, Self::Search)
    }
}

fn serialize_browse_mode<S: serde::Serializer>(
    mode: &BrowseMode,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_bool(mode.is_search())
}

#[derive(Debug, Serialize)]
pub struct BrowseView {
    pub query: String,
    pub heading: &'static str,
    pub summary: String,
    pub totals: String,
    pub sections: Vec<BrowseSection>,
    pub next_cursor: Option<String>,
    pub empty_message: Option<&'static str>,
    #[serde(rename = "is_search", serialize_with = "serialize_browse_mode")]
    pub mode: BrowseMode,
}

impl BrowseView {
    pub fn is_search(&self) -> bool {
        self.mode.is_search()
    }

    pub fn primary_cards(&self) -> &[BrowseCard] {
        self.sections
            .iter()
            .find(|section| !section.collapsible)
            .map_or(&[], |section| section.cards.as_slice())
    }

    pub fn loaded_count(&self) -> usize {
        self.primary_cards().len()
    }

    pub fn more_url(&self, cursor: &str, append: bool) -> String {
        let mut params = form_urlencoded::Serializer::new(String::new());
        if !self.query.is_empty() {
            params.append_pair("query", &self.query);
        }
        params.append_pair("cursor", cursor);
        if append {
            params.append_pair("append", "true");
        }
        format!("/watchlists?{}", params.finish())
    }

    pub fn build(
        summaries: &[WatchlistSummary],
        filters: &BrowseFilters,
    ) -> Result<Self, BrowseError> {
        plan::from_summaries(summaries, filters)
    }

    pub fn section_cards(
        summaries: &[WatchlistSummary],
        section_key: &str,
    ) -> Option<Vec<BrowseCard>> {
        let lifecycle = WatchlistLifecycle::from_section_key(section_key)?;
        let mut ordered: Vec<_> = summaries
            .iter()
            .filter(|summary| summary.lifecycle() == lifecycle)
            .collect();
        ordered.sort_by(|left, right| compare_recency(left, right));
        Some(
            ordered
                .into_iter()
                .map(|summary| browse_card(summary, "", ""))
                .collect(),
        )
    }

    pub(crate) async fn load(
        lists: &Watchlists,
        filters: &BrowseFilters,
    ) -> Result<Self, BrowseLoadError> {
        let transaction = lists.0.begin().await?;
        let (headers, counts) = headers_with_counts(&transaction).await?;
        let planned = plan::from_records(&headers, &counts, filters)?;
        let summaries =
            hydrate_with_counts(&transaction, headers, &counts, &planned.card_ids).await?;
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
        let mut matched: Vec<_> = headers
            .into_iter()
            .filter(|header| {
                let item_counts = counts.get(&header.id).copied().unwrap_or_default();
                WatchlistLifecycle::classify(
                    item_counts.total_items,
                    item_counts.watched_items,
                    header.is_paused(),
                ) == lifecycle
            })
            .collect();
        matched.sort_by(WatchlistRecord::compare_recency);
        let matched_ids: Vec<i64> = matched.iter().map(|header| header.id).collect();
        let summaries = hydrate_with_counts(&transaction, matched, &counts, &matched_ids).await?;
        transaction.commit().await?;
        Ok(Some(
            summaries
                .iter()
                .map(|summary| browse_card(summary, "", ""))
                .collect(),
        ))
    }
}

async fn headers_with_counts(
    database: &impl ConnectionTrait,
) -> Result<(Vec<WatchlistRecord>, HashMap<i64, ItemCounts>), DbErr> {
    let headers = storage::all_watchlists(database).await?;
    let header_ids: Vec<i64> = headers.iter().map(|header| header.id).collect();
    let counts = storage::counts_for(database, &header_ids).await?;
    Ok((headers, counts))
}

pub(super) fn browse_card(summary: &WatchlistSummary, query: &str, cursor: &str) -> BrowseCard {
    card(
        summary,
        CardContext {
            surface: WatchlistSurface::Browse,
            target: "#watchlist-browse",
            menu_id: &format!("card-menu-{}-browse", summary.watchlist.id),
            lineup_id: "",
            query,
            cursor,
            up_next: false,
        },
    )
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct BrowseKeyset {
    #[serde(skip_serializing_if = "Option::is_none")]
    last_watched_at: Option<String>,
    created_at: String,
    id: i64,
}

impl BrowseKeyset {
    pub(super) fn from_record(record: &WatchlistRecord) -> Self {
        Self {
            last_watched_at: record.last_watched_at.clone(),
            created_at: record.created_at.clone(),
            id: record.id,
        }
    }

    pub(super) fn is_before(&self, record: &WatchlistRecord) -> bool {
        (&self.last_watched_at, &self.created_at, self.id)
            < (&record.last_watched_at, &record.created_at, record.id)
    }
}

#[derive(Deserialize, Serialize)]
struct Cursor {
    #[serde(flatten)]
    key: BrowseKeyset,
    #[serde(skip_serializing_if = "Option::is_none")]
    search: Option<String>,
}

fn decode(cursor: &str, search: Option<&str>) -> Result<BrowseKeyset, BrowseError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(cursor)
        .map_err(|_| BrowseError::InvalidCursor)?;
    let cursor: Cursor = serde_json::from_slice(&bytes).map_err(|_| BrowseError::InvalidCursor)?;
    (cursor.search.as_deref() == search)
        .then_some(cursor.key)
        .ok_or(BrowseError::InvalidCursor)
}

fn encode(key: &BrowseKeyset, search: &Option<String>) -> Result<String, BrowseError> {
    serde_json::to_vec(&Cursor {
        key: key.clone(),
        search: search.clone(),
    })
    .map(|bytes| URL_SAFE_NO_PAD.encode(bytes))
    .map_err(|_| BrowseError::InvalidCursor)
}
