mod card;
mod load;
mod plan;

pub(crate) use card::{
    lineup_card, mark_priority_covers, next_item_label, next_item_with_parent_label,
};
pub(crate) use load::BrowseLoadError;

use super::format::format_count;
use super::{WatchlistLifecycle, WatchlistSummary, WatchlistSurface, compare_recency};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use card::{CardContext, card};
use serde::{Deserialize, Serialize};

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

fn serialize_browse_mode<S>(mode: &BrowseMode, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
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

    pub fn has_collapsible_sections(&self) -> bool {
        self.sections.iter().any(|section| section.collapsible)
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

    pub fn more_page_url(&self, cursor: &str) -> String {
        more_url(&self.query, cursor, false)
    }

    pub fn more_chunk_url(&self, cursor: &str) -> String {
        more_url(&self.query, cursor, true)
    }

    /// # Errors
    ///
    /// Returns [`BrowseError::InvalidCursor`] when a cursor was made for another
    /// search input.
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
        let mut ordered = summaries
            .iter()
            .filter(|summary| summary.lifecycle() == lifecycle)
            .collect::<Vec<_>>();
        ordered.sort_by(|left, right| compare_recency(left, right));
        Some(
            ordered
                .into_iter()
                .map(|summary| browse_card(summary, "", ""))
                .collect(),
        )
    }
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

impl BrowseSection {
    pub fn count_label(&self) -> String {
        format_count(self.card_count)
    }
}

fn more_url(query: &str, cursor: &str, append: bool) -> String {
    let mut params = form_urlencoded::Serializer::new(String::new());
    if !query.is_empty() {
        params.append_pair("query", query);
    }
    params.append_pair("cursor", cursor);
    if append {
        params.append_pair("append", "true");
    }
    format!("/watchlists?{}", params.finish())
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(super) struct BrowseKeyset {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) last_watched_at: Option<String>,
    pub(super) created_at: String,
    pub(super) id: i64,
}

impl BrowseKeyset {
    pub(super) fn from_record(record: &super::WatchlistRecord) -> Self {
        Self {
            last_watched_at: record.last_watched_at.clone(),
            created_at: record.created_at.clone(),
            id: record.id,
        }
    }

    pub(super) fn is_before(&self, record: &super::WatchlistRecord) -> bool {
        self.last_watched_at
            .cmp(&record.last_watched_at)
            .then_with(|| self.created_at.cmp(&record.created_at))
            .then_with(|| self.id.cmp(&record.id))
            .is_lt()
    }
}

#[derive(Deserialize, Serialize)]
struct Cursor {
    #[serde(skip_serializing_if = "Option::is_none")]
    last_watched_at: Option<String>,
    created_at: String,
    id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    search: Option<String>,
}

fn decode(cursor: &str, search: Option<&str>) -> Result<BrowseKeyset, BrowseError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(cursor)
        .map_err(|_| BrowseError::InvalidCursor)?;
    let cursor: Cursor = serde_json::from_slice(&bytes).map_err(|_| BrowseError::InvalidCursor)?;
    if cursor.search.as_deref() != search {
        return Err(BrowseError::InvalidCursor);
    }
    Ok(BrowseKeyset {
        last_watched_at: cursor.last_watched_at,
        created_at: cursor.created_at,
        id: cursor.id,
    })
}

fn encode(keyset: &BrowseKeyset, search: &Option<String>) -> Result<String, BrowseError> {
    let cursor = Cursor {
        last_watched_at: keyset.last_watched_at.clone(),
        created_at: keyset.created_at.clone(),
        id: keyset.id,
        search: search.clone(),
    };
    serde_json::to_vec(&cursor)
        .map(|bytes| URL_SAFE_NO_PAD.encode(bytes))
        .map_err(|_| BrowseError::InvalidCursor)
}
