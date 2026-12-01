//! Watchlist home and search presentation.
//!
//! One feature-owned transformation turns typed summaries into the home grid:
//! ordering, Unicode name search, continuation cursors, lifecycle sections and
//! the card labels v1 showed. Web responses only choose the full page or the
//! search fragment; they do not re-implement these rules.

use super::discovery::folded;
use super::{MediaType, WatchlistItem, WatchlistLifecycle, WatchlistSummary, compare_recency};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
const PAGE_SIZE: usize = 50;
const TMDB_POSTER_PREFIX: &str = "https://image.tmdb.org/t/p/w500/";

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
    pub next_label: Option<String>,
    pub paused_since: Option<String>,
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
        let sections = if search.is_some() {
            single_section(cards.into_iter().map(|(_, card)| card).collect())
        } else {
            lifecycle_sections(cards)
        };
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
}

fn summary_line(query: &str, matches: usize, total: usize) -> String {
    if query.is_empty() {
        return String::new();
    }
    format!(
        "{matches} of {total} watchlist{}",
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
        "{watchlists} watchlist{}, {items} item{}",
        if watchlists == 1 { "" } else { "s" },
        if items == 1 { "" } else { "s" }
    )
}

fn single_section(cards: Vec<BrowseCard>) -> Vec<BrowseSection> {
    (!cards.is_empty())
        .then_some(BrowseSection {
            title: None,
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
        ("Watchlists", false, true, rotation),
        ("Completed", true, false, completed),
        ("Empty", true, false, empty),
        ("Paused", true, false, paused),
    ];
    groups
        .into_iter()
        .filter(|(_, _, create_tile, cards)| *create_tile || !cards.is_empty())
        .map(|(title, collapsible, create_tile, cards)| BrowseSection {
            title: Some(title),
            collapsible,
            create_tile,
            cards,
        })
        .collect()
}

struct CardContext<'a> {
    surface: &'static str,
    target: &'static str,
    menu_id: &'a str,
    lineup_id: &'a str,
    query: &'a str,
    cursor: &'a str,
    up_next: bool,
}

pub(crate) fn lineup_card(
    summary: &WatchlistSummary,
    surface: &'static str,
    target: &'static str,
    menu_scope: &str,
    lineup_id: Option<i64>,
) -> BrowseCard {
    let menu_id = format!("card-menu-{}-{menu_scope}", summary.watchlist.id);
    let lineup_id = lineup_id.map(|id| id.to_string()).unwrap_or_default();
    card(
        summary,
        CardContext {
            surface,
            target,
            menu_id: &menu_id,
            lineup_id: &lineup_id,
            query: "",
            cursor: "",
            up_next: true,
        },
    )
}

fn card(summary: &WatchlistSummary, context: CardContext<'_>) -> BrowseCard {
    let stats = &summary.stats;
    let cover = stats.cover_image.as_deref().unwrap_or_default();
    let next_item = stats.next_unwatched.as_ref();
    let (featured_title, featured_subtitle) = featured(summary);
    BrowseCard {
        id: summary.watchlist.id,
        name: summary.watchlist.name.clone(),
        watched: stats.watched_items,
        total: stats.total_items,
        progress: stats.progress,
        complete: summary.is_completed(),
        show_progress: stats.watched_items > 0,
        cover: poster(cover),
        cover_is_episode: stats.cover_media_type == Some(MediaType::Episode),
        next_label: next_item.map(next_label),
        paused_since: summary.watchlist.paused_at.as_deref().map(paused_date),
        surface: context.surface,
        target: context.target,
        menu_id: context.menu_id.to_owned(),
        lineup_id: context.lineup_id.to_owned(),
        query: context.query.to_owned(),
        cursor: context.cursor.to_owned(),
        next_item_id: next_item.map(|item| item.id),
        next_title: next_item.map(|item| item.title.clone()).unwrap_or_default(),
        can_skip: summary.eligible() && next_item.is_some(),
        can_rotate: next_item.is_some() && !summary.is_paused(),
        paused: summary.is_paused(),
        up_next: context.up_next,
        featured_title,
        featured_subtitle,
    }
}

fn featured(summary: &WatchlistSummary) -> (String, Option<String>) {
    let Some(item) = summary.stats.next_unwatched.as_ref() else {
        return (summary.watchlist.name.clone(), None);
    };
    match item
        .parent_title
        .as_deref()
        .filter(|title| !title.is_empty())
    {
        Some(parent) => (parent.to_owned(), Some(next_label(item))),
        None => (item.title.clone(), None),
    }
}

pub(crate) fn next_item_label(item: &WatchlistItem) -> String {
    next_label(item)
}

pub(crate) fn next_item_with_parent_label(item: &WatchlistItem) -> String {
    let detail = next_label(item);
    let Some(parent_title) = item
        .parent_title
        .as_deref()
        .filter(|title| !title.is_empty())
    else {
        return detail;
    };
    if detail == item.title {
        return parent_title.to_owned();
    }
    match detail
        .split(" • ")
        .next()
        .filter(|marker| !marker.is_empty())
    {
        Some(marker) => format!("{parent_title} • {marker}"),
        None => parent_title.to_owned(),
    }
}

fn next_label(item: &WatchlistItem) -> String {
    let episode = item
        .episode
        .as_deref()
        .filter(|episode| !episode.is_empty());
    let Some(episode) = episode else {
        return item.title.clone();
    };
    if !matches!(item.media_type, MediaType::Episode | MediaType::Anime) {
        return format!("{episode} • {}", item.title);
    }
    let marker = match (item.source.as_str(), item.season) {
        ("custom", _) => episode.to_owned(),
        (_, Some(season)) => format!("S{season}:E{episode}"),
        (_, None) => format!("E{episode}"),
    };
    format!("{marker} • {}", item.title)
}

fn paused_date(value: &str) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let date = value.split(['T', ' ']).next().unwrap_or(value);
    let mut parts = date.split('-');
    let (Some(year), Some(month), Some(day)) = (parts.next(), parts.next(), parts.next()) else {
        return value.to_owned();
    };
    let (Ok(month), Ok(day)) = (month.parse::<usize>(), day.parse::<u32>()) else {
        return value.to_owned();
    };
    let Some(name) = month.checked_sub(1).and_then(|month| MONTHS.get(month)) else {
        return value.to_owned();
    };
    format!("{name} {day}, {year}")
}

fn poster(path: &str) -> String {
    super::poster::poster_url(path, TMDB_POSTER_PREFIX)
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
