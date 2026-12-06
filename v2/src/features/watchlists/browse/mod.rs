//! Watchlist home and search presentation.
//!
//! One feature-owned transformation turns typed summaries into the home grid:
//! ordering, Unicode name search, continuation cursors, lifecycle sections and
//! the card labels v1 showed. Web responses only choose the full page or the
//! search fragment; they do not re-implement these rules.

mod card;

pub(crate) use card::{
    lineup_card, mark_priority_covers, next_item_label, next_item_with_parent_label,
};

use super::discovery::folded;
use super::format::format_count;
use super::{WatchlistLifecycle, WatchlistSummary, compare_recency};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use card::{CardContext, card};
use serde::{Deserialize, Serialize};

const PAGE_SIZE: usize = 50;

/// Normalized home inputs shared by the full page and search fragment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BrowseFilters {
    pub query: String,
    pub cursor: Option<String>,
}

/// A rejected browse continuation.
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

/// One rendered section of the home grid.
#[derive(Debug, Serialize)]
pub struct BrowseSection {
    pub title: Option<&'static str>,
    #[serde(skip_serializing)]
    pub key: &'static str,
    pub collapsible: bool,
    pub create_tile: bool,
    pub cards: Vec<BrowseCard>,
}

/// One watchlist summary card with v1 display labels.
#[derive(Debug, Serialize)]
pub struct BrowseCard {
    pub id: i64,
    pub name: String,
    pub watched: usize,
    pub total: usize,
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
    pub surface: &'static str,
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

/// A complete home or search result, ready for the template.
#[derive(Debug, Serialize)]
pub struct BrowseView {
    pub query: String,
    pub heading: &'static str,
    pub summary: String,
    pub totals: String,
    pub sections: Vec<BrowseSection>,
    pub next_cursor: Option<String>,
    pub empty_message: Option<&'static str>,
    pub is_search: bool,
}

impl BrowseView {
    /// Applies v1 ordering, search, grouping and continuation to typed summaries.
    ///
    /// # Errors
    ///
    /// Returns [`BrowseError::InvalidCursor`] when a cursor was made for another
    /// search input.
    pub fn build(
        summaries: &[WatchlistSummary],
        filters: &BrowseFilters,
    ) -> Result<Self, BrowseError> {
        let query = filters.query.trim().to_owned();
        let search = (!query.is_empty()).then(|| folded(&query));
        let mut ordered = summaries.iter().collect::<Vec<_>>();
        ordered.sort_by(|left, right| compare_recency(left, right));
        if let Some(search) = &search {
            ordered.retain(|summary| folded(&summary.watchlist.name).contains(search));
        }
        let total_matches = ordered.len();
        let offset = match &filters.cursor {
            Some(cursor) => decode(cursor, search.as_deref())?,
            None => 0,
        };
        let page_size = if search.is_some() {
            PAGE_SIZE
        } else {
            total_matches
        };
        let cards = ordered
            .into_iter()
            .skip(offset)
            .take(page_size)
            .map(|summary| {
                (
                    summary.lifecycle(),
                    card(
                        summary,
                        CardContext {
                            surface: "browse",
                            target: "#watchlist-browse",
                            menu_id: &format!("card-menu-{}-browse", summary.watchlist.id),
                            lineup_id: "",
                            query: &query,
                            cursor: filters.cursor.as_deref().unwrap_or(""),
                            up_next: false,
                        },
                    ),
                )
            })
            .collect::<Vec<_>>();
        let next_cursor = (offset.saturating_add(page_size) < total_matches)
            .then(|| encode(offset.saturating_add(page_size), &search))
            .transpose()?;
        let mut sections = if search.is_some() {
            single_section(cards.into_iter().map(|(_, card)| card).collect())
        } else {
            lifecycle_sections(cards)
        };
        if let Some(primary) = sections.iter_mut().find(|section| !section.collapsible) {
            mark_priority_covers(&mut primary.cards);
        }
        Ok(Self {
            summary: summary_line(&query, total_matches, summaries.len()),
            totals: totals_line(summaries),
            query,
            heading: if search.is_some() {
                "Search results"
            } else {
                "Watchlists"
            },
            sections,
            next_cursor,
            empty_message: (total_matches == 0).then_some(if search.is_some() {
                "No watchlists match your search."
            } else {
                "No watchlists yet."
            }),
            is_search: search.is_some(),
        })
    }

    /// Builds cards for one collapsible lifecycle section loaded on demand.
    pub fn section_cards(
        summaries: &[WatchlistSummary],
        section_key: &str,
    ) -> Option<Vec<BrowseCard>> {
        let lifecycle = match section_key {
            "completed" => WatchlistLifecycle::Completed,
            "empty" => WatchlistLifecycle::Empty,
            "paused" => WatchlistLifecycle::Paused,
            _ => return None,
        };
        let mut ordered = summaries
            .iter()
            .filter(|summary| summary.lifecycle() == lifecycle)
            .collect::<Vec<_>>();
        ordered.sort_by(|left, right| compare_recency(left, right));
        Some(
            ordered
                .into_iter()
                .map(|summary| {
                    card(
                        summary,
                        CardContext {
                            surface: "browse",
                            target: "#watchlist-browse",
                            menu_id: &format!("card-menu-{}-browse", summary.watchlist.id),
                            lineup_id: "",
                            query: "",
                            cursor: "",
                            up_next: false,
                        },
                    )
                })
                .collect(),
        )
    }
}

impl BrowseSection {
    pub fn count_label(&self) -> String {
        format_count(self.cards.len())
    }
}

fn summary_line(query: &str, matches: usize, total: usize) -> String {
    if query.is_empty() {
        return String::new();
    }
    format!(
        "{} of {} watchlist{}",
        format_count(matches),
        format_count(total),
        if total == 1 { "" } else { "s" }
    )
}

fn totals_line(summaries: &[WatchlistSummary]) -> String {
    let watchlists = summaries.len();
    let items = summaries
        .iter()
        .map(|summary| summary.stats.total_items)
        .sum::<usize>();
    format!(
        "{} watchlist{}, {} item{}",
        format_count(watchlists),
        if watchlists == 1 { "" } else { "s" },
        format_count(items),
        if items == 1 { "" } else { "s" }
    )
}

fn single_section(cards: Vec<BrowseCard>) -> Vec<BrowseSection> {
    (!cards.is_empty())
        .then_some(BrowseSection {
            title: None,
            key: "",
            collapsible: false,
            create_tile: true,
            cards,
        })
        .into_iter()
        .collect()
}

fn lifecycle_sections(cards: Vec<(WatchlistLifecycle, BrowseCard)>) -> Vec<BrowseSection> {
    let (rotation, completed, empty, paused) = cards.into_iter().fold(
        (Vec::new(), Vec::new(), Vec::new(), Vec::new()),
        |(mut rotation, mut completed, mut empty, mut paused), (lifecycle, card)| {
            match lifecycle {
                WatchlistLifecycle::Empty => empty.push(card),
                WatchlistLifecycle::Completed => completed.push(card),
                WatchlistLifecycle::Paused => paused.push(card),
                WatchlistLifecycle::Rotation => rotation.push(card),
            }
            (rotation, completed, empty, paused)
        },
    );
    let groups = [
        ("Watchlists", "", false, true, rotation),
        ("Completed", "completed", true, false, completed),
        ("Empty", "empty", true, false, empty),
        ("Paused", "paused", true, false, paused),
    ];
    groups
        .into_iter()
        .filter(|(_, _, _, create_tile, cards)| *create_tile || !cards.is_empty())
        .map(
            |(title, key, collapsible, create_tile, cards)| BrowseSection {
                title: Some(title),
                key,
                collapsible,
                create_tile,
                cards,
            },
        )
        .collect()
}

#[derive(Deserialize, Serialize)]
struct Cursor {
    offset: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    search: Option<String>,
}

fn decode(cursor: &str, search: Option<&str>) -> Result<usize, BrowseError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(cursor)
        .map_err(|_| BrowseError::InvalidCursor)?;
    let cursor: Cursor = serde_json::from_slice(&bytes).map_err(|_| BrowseError::InvalidCursor)?;
    if cursor.search.as_deref() != search {
        return Err(BrowseError::InvalidCursor);
    }
    Ok(cursor.offset)
}

fn encode(offset: usize, search: &Option<String>) -> Result<String, BrowseError> {
    let cursor = Cursor {
        offset,
        search: search.clone(),
    };
    serde_json::to_vec(&cursor)
        .map(|bytes| URL_SAFE_NO_PAD.encode(bytes))
        .map_err(|_| BrowseError::InvalidCursor)
}
