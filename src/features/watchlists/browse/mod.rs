mod plan;

use super::format::{format_count, format_paused_date};
use super::snapshot::hydrate_with_counts;
use super::storage::{self, ItemCounts};
use super::{
    MediaType, WatchlistItem, WatchlistLifecycle, WatchlistRecord, WatchlistSummary, Watchlists, compare_recency,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sea_orm::{ConnectionTrait, DbErr, TransactionTrait};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub(super) const PAGE_SIZE: usize = 50;
pub(super) const MAX_LOADED_WATERMARK: usize = 2_000;
const TMDB_POSTER_PREFIX: &str = "https://image.tmdb.org/t/p/w500/";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum WatchlistSurface {
    #[serde(rename = "home")]
    Home,
    #[serde(rename = "browse")]
    Browse,
    #[serde(rename = "detail")]
    Detail,
    #[serde(rename = "watch-now")]
    WatchNow,
    #[serde(rename = "lineup")]
    Lineup,
}
impl WatchlistSurface {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Browse => "browse",
            Self::Detail => "detail",
            Self::WatchNow => "watch-now",
            Self::Lineup => "lineup",
        }
    }
    pub fn from_card_menu(raw: &str) -> Option<Self> {
        match raw {
            "browse" => Some(Self::Browse),
            "watch-now" => Some(Self::WatchNow),
            "lineup" => Some(Self::Lineup),
            _ => None,
        }
    }
    pub fn from_delete(raw: &str) -> Self {
        match raw {
            "detail" => Self::Detail,
            "watch-now" => Self::WatchNow,
            "lineup" => Self::Lineup,
            _ => Self::Home,
        }
    }
    pub fn from_lifecycle(raw: &str) -> Self {
        match raw {
            "watch-now" => Self::WatchNow,
            "lineup" => Self::Lineup,
            _ => Self::Browse,
        }
    }
    pub const fn card_target(self) -> Option<&'static str> {
        match self {
            Self::Browse => Some("#watchlist-browse"),
            Self::WatchNow => Some("#watch-now"),
            Self::Lineup => Some("#lineup-detail"),
            Self::Home | Self::Detail => None,
        }
    }
}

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
impl BrowseCard {
    pub fn watched_label(&self) -> String {
        format_count(self.watched)
    }
    pub fn total_label(&self) -> String {
        format_count(self.total)
    }
    pub fn menu_url(&self) -> String {
        let mut params = form_urlencoded::Serializer::new(String::new());
        params.append_pair("surface", self.surface.as_str()).append_pair("menuId", &self.menu_id);
        for (key, value) in
            [("lineupId", self.lineup_id.as_str()), ("query", self.query.as_str()), ("cursor", self.cursor.as_str())]
        {
            if !value.is_empty() {
                params.append_pair(key, value);
            }
        }
        format!("/watchlists/{}/menu?{}", self.id, params.finish())
    }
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
fn serialize_browse_mode<S: serde::Serializer>(mode: &BrowseMode, serializer: S) -> Result<S::Ok, S::Error> {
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
        self.sections.iter().find(|section| !section.collapsible).map_or(&[], |section| section.cards.as_slice())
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
    pub fn build(summaries: &[WatchlistSummary], filters: &BrowseFilters) -> Result<Self, BrowseError> {
        plan::from_summaries(summaries, filters)
    }
    pub fn section_cards(summaries: &[WatchlistSummary], section_key: &str) -> Option<Vec<BrowseCard>> {
        let lifecycle = WatchlistLifecycle::from_section_key(section_key)?;
        let mut ordered: Vec<_> = summaries.iter().filter(|summary| summary.lifecycle() == lifecycle).collect();
        ordered.sort_by(|left, right| compare_recency(left, right));
        Some(ordered.into_iter().map(|summary| browse_card(summary, "", "")).collect())
    }
    pub(crate) async fn load(lists: &Watchlists, filters: &BrowseFilters) -> Result<Self, BrowseLoadError> {
        let transaction = lists.0.begin().await?;
        let (headers, counts) = headers_with_counts(&transaction).await?;
        let planned = plan::from_records(&headers, &counts, filters)?;
        let summaries = hydrate_with_counts(&transaction, headers, &counts, &planned.card_ids).await?;
        transaction.commit().await?;
        Ok(planned.finish(&summaries))
    }
    pub(crate) async fn load_section(lists: &Watchlists, section_key: &str) -> Result<Option<Vec<BrowseCard>>, DbErr> {
        let Some(lifecycle) = WatchlistLifecycle::from_section_key(section_key) else {
            return Ok(None);
        };
        let transaction = lists.0.begin().await?;
        let (headers, counts) = headers_with_counts(&transaction).await?;
        let mut matched: Vec<_> = headers
            .into_iter()
            .filter(|header| {
                let item_counts = counts.get(&header.id).copied().unwrap_or_default();
                WatchlistLifecycle::classify(item_counts.total_items, item_counts.watched_items, header.is_paused())
                    == lifecycle
            })
            .collect();
        matched.sort_by(WatchlistRecord::compare_recency);
        let matched_ids: Vec<i64> = matched.iter().map(|header| header.id).collect();
        let summaries = hydrate_with_counts(&transaction, matched, &counts, &matched_ids).await?;
        transaction.commit().await?;
        Ok(Some(summaries.iter().map(|summary| browse_card(summary, "", "")).collect()))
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

pub(crate) fn mark_priority_covers(cards: &mut [BrowseCard]) {
    for card in cards.iter_mut().take(4).filter(|card| !card.cover.is_empty()).take(2) {
        card.priority_cover = true;
    }
}
pub(super) fn browse_card(summary: &WatchlistSummary, query: &str, cursor: &str) -> BrowseCard {
    build_card(
        summary,
        WatchlistSurface::Browse,
        "#watchlist-browse",
        &format!("card-menu-{}-browse", summary.watchlist.id),
        "",
        query,
        cursor,
        false,
    )
}
pub(crate) fn lineup_card(
    summary: &WatchlistSummary,
    surface: WatchlistSurface,
    menu_scope: &str,
    lineup_id: Option<i64>,
) -> BrowseCard {
    let menu_id = format!("card-menu-{}-{menu_scope}", summary.watchlist.id);
    let lineup_id = lineup_id.map(|id| id.to_string()).unwrap_or_default();
    build_card(summary, surface, surface.card_target().unwrap_or("#watch-now"), &menu_id, &lineup_id, "", "", true)
}

#[allow(clippy::too_many_arguments)]
fn build_card(
    summary: &WatchlistSummary,
    surface: WatchlistSurface,
    target: &'static str,
    menu_id: &str,
    lineup_id: &str,
    query: &str,
    cursor: &str,
    up_next: bool,
) -> BrowseCard {
    let stats = &summary.stats;
    let next_item = stats.next_unwatched.as_ref();
    let (featured_title, featured_subtitle) = match next_item {
        None => (summary.watchlist.name.clone(), None),
        Some(item) => match item.parent_title.as_deref().filter(|title| !title.is_empty()) {
            Some(parent) => (parent.to_owned(), Some(next_item_label(item))),
            None => (item.title.clone(), None),
        },
    };
    BrowseCard {
        id: summary.watchlist.id,
        name: summary.watchlist.name.clone(),
        watched: stats.watched_items,
        total: stats.total_items,
        progress: stats.progress,
        complete: summary.is_completed(),
        show_progress: stats.watched_items > 0,
        cover: super::poster_url(stats.cover_image.as_deref().unwrap_or_default(), TMDB_POSTER_PREFIX),
        cover_is_episode: stats.cover_media_type == Some(MediaType::Episode),
        priority_cover: false,
        next_label: next_item.map(next_item_label),
        paused_since: summary.watchlist.paused_at.as_deref().and_then(format_paused_date),
        paused_at_iso: summary.watchlist.paused_at.clone(),
        surface,
        target,
        menu_id: menu_id.to_owned(),
        lineup_id: lineup_id.to_owned(),
        query: query.to_owned(),
        cursor: cursor.to_owned(),
        next_item_id: next_item.map(|item| item.id),
        next_title: next_item.map(|item| item.title.clone()).unwrap_or_default(),
        can_skip: summary.eligible() && next_item.is_some(),
        can_rotate: next_item.is_some() && !summary.is_paused(),
        paused: summary.is_paused(),
        up_next,
        featured_title,
        featured_subtitle,
    }
}

pub(crate) fn next_item_label(item: &WatchlistItem) -> String {
    let Some(episode) = item.episode.as_deref().filter(|episode| !episode.is_empty()) else {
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
pub(crate) fn next_item_with_parent_label(item: &WatchlistItem) -> String {
    let detail = next_item_label(item);
    let Some(parent_title) = item.parent_title.as_deref().filter(|title| !title.is_empty()) else {
        return detail;
    };
    if detail == item.title {
        return parent_title.to_owned();
    }
    match detail.split(" • ").next().filter(|marker| !marker.is_empty()) {
        Some(marker) => format!("{parent_title} • {marker}"),
        None => parent_title.to_owned(),
    }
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
        Self { last_watched_at: record.last_watched_at.clone(), created_at: record.created_at.clone(), id: record.id }
    }
    pub(super) fn is_before(&self, record: &WatchlistRecord) -> bool {
        (&self.last_watched_at, &self.created_at, self.id) < (&record.last_watched_at, &record.created_at, record.id)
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
    let bytes = URL_SAFE_NO_PAD.decode(cursor).map_err(|_| BrowseError::InvalidCursor)?;
    let cursor: Cursor = serde_json::from_slice(&bytes).map_err(|_| BrowseError::InvalidCursor)?;
    (cursor.search.as_deref() == search).then_some(cursor.key).ok_or(BrowseError::InvalidCursor)
}
fn encode(key: &BrowseKeyset, search: &Option<String>) -> Result<String, BrowseError> {
    serde_json::to_vec(&Cursor { key: key.clone(), search: search.clone() })
        .map(|bytes| URL_SAFE_NO_PAD.encode(bytes))
        .map_err(|_| BrowseError::InvalidCursor)
}
