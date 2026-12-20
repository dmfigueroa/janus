//! Feature-owned watchlist detail timeline presentation.

mod chunk;
mod details;
mod fragments;
mod row;
mod runs;
mod span;
mod watched_patch;

pub(super) const INITIAL_ROWS: usize = 25;
pub(super) use chunk::slice_window;

use super::dialog::WatchlistForm;
use super::format::format_count;
use super::{
    ItemOrderMode, MediaType, WatchlistDetail, WatchlistItem, WatchlistSnapshot, WatchlistSummary,
};
use askama::Template;
use row::{Row, poster};
use runs::{ReleaseSection, Run, TimelineSections};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TimelineMode {
    #[default]
    Index,
    Reel,
}

impl TimelineMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Index => "index",
            Self::Reel => "reel",
        }
    }

    pub const fn is_reel(self) -> bool {
        matches!(self, Self::Reel)
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "index" => Some(Self::Index),
            "reel" => Some(Self::Reel),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimelineFilters {
    pub query: String,
    pub unwatched: bool,
    pub focus: Option<i64>,
    pub mode: TimelineMode,
}

impl TimelineFilters {
    pub fn new(query: impl Into<String>, unwatched: bool) -> Self {
        Self {
            query: query.into(),
            unwatched,
            focus: None,
            mode: TimelineMode::Index,
        }
    }

    pub(crate) fn normalized_query(&self) -> String {
        self.query.trim().to_ascii_lowercase()
    }
}

impl Default for TimelineFilters {
    fn default() -> Self {
        Self::new("", true)
    }
}

#[derive(Debug)]
pub struct TimelineView {
    id: i64,
    name: String,
    description: String,
    description_expandable: bool,
    custom: bool,
    progress: u64,
    watched: i64,
    total: i64,
    query: String,
    unwatched: bool,
    mode: TimelineMode,
    sections: TimelineSections,
    default_focus: Option<Row>,
    next_after: Option<i64>,
    continues_year: bool,
    shared_episode_parent: Option<String>,
    focus: Option<i64>,
    paused: bool,
    form: WatchlistForm,
}

impl TimelineView {
    pub fn watched_label(&self) -> String {
        format_count(self.watched)
    }
    pub fn total_label(&self) -> String {
        format_count(self.total)
    }
    pub fn complete(&self) -> bool {
        self.total > 0 && self.watched == self.total
    }
    pub fn progress_ratio(&self) -> String {
        progress_ratio(self.progress)
    }

    pub fn new(detail: &WatchlistDetail, filters: &TimelineFilters) -> Self {
        Self::from_parts(&detail.watchlist, &detail.items, filters, &[], None)
    }

    pub(crate) fn with_expanded(
        snapshot: &WatchlistSnapshot,
        filters: &TimelineFilters,
        expanded_item_ids: &[i64],
    ) -> Self {
        Self::from_parts(
            &snapshot.watchlist,
            &snapshot.items,
            filters,
            expanded_item_ids,
            None,
        )
    }

    fn from_parts(
        summary: &WatchlistSummary,
        items: &[WatchlistItem],
        filters: &TimelineFilters,
        expanded_item_ids: &[i64],
        after: Option<i64>,
    ) -> Self {
        let list = &summary.watchlist;
        let stats = &summary.stats;
        let query = filters.normalized_query();
        let custom = list.item_order_mode == ItemOrderMode::Custom;
        let description = list.description.clone().unwrap_or_default();
        let description_expandable =
            description.chars().count() > 220 || description.lines().count() > 3;
        let filtered: Vec<&WatchlistItem> = items
            .iter()
            .filter(|item| item.matches_text(&query))
            .collect();
        let focus = filters
            .focus
            .filter(|id| filtered.iter().any(|item| item.id == *id));
        let mut eager_ids = expanded_item_ids.to_vec();
        if let Some(focused_id) = focus {
            eager_ids.push(focused_id);
        }
        let shared_episode_parent = shared_episode_parent(&filtered);
        let default_focus = filtered
            .iter()
            .find(|item| !item.is_watched)
            .or_else(|| filtered.first().filter(|_| !filters.unwatched))
            .map(|item| Row::from_item(item, custom, false));
        let chunk = chunk::window(&filtered, filters.unwatched, &eager_ids, after);
        Self {
            id: list.id,
            name: list.name.clone(),
            description,
            description_expandable,
            custom,
            progress: stats.progress,
            watched: stats.watched_items,
            total: stats.total_items,
            query: filters.query.clone(),
            unwatched: filters.unwatched,
            mode: filters.mode,
            default_focus,
            next_after: chunk.next_after,
            continues_year: chunk.continues_year,
            sections: runs::build_sections(chunk.items, custom, filters.unwatched, &eager_ids),
            shared_episode_parent,
            focus,
            paused: list.paused_at.is_some(),
            form: WatchlistForm::edit(list),
        }
    }

    fn is_empty(&self) -> bool {
        self.sections.is_empty()
    }

    fn custom_runs(&self) -> &[Run] {
        self.sections.custom_runs()
    }

    fn release_sections(&self) -> &[ReleaseSection] {
        self.sections.release_sections()
    }

    fn mode_str(&self) -> &'static str {
        self.mode.as_str()
    }

    fn is_reel(&self) -> bool {
        self.mode.is_reel()
    }

    fn shared_episode_parent(&self) -> Option<&str> {
        self.shared_episode_parent.as_deref()
    }

    fn focused_row(&self) -> Option<&Row> {
        self.focus
            .and_then(|id| self.sections.find_row(|row| row.id == id))
            .or_else(|| self.default_focused_row())
    }

    fn default_focused_row(&self) -> Option<&Row> {
        self.default_focus.as_ref()
    }

    fn focused_id(&self) -> Option<i64> {
        self.focus
            .or_else(|| self.default_focused_row().map(|row| row.id))
    }

    fn focus_query(&self) -> String {
        self.focus
            .map(|id| format!("&focus={id}"))
            .unwrap_or_default()
    }

    pub fn render_page(&self) -> Result<String, askama::Error> {
        Page {
            view: self,
            form: &self.form,
            message: "",
            nav: crate::features::PrimaryNav::lists(),
            progress_oob: false,
        }
        .render()
    }

    pub fn render_fragment(&self, message: &str) -> Result<String, askama::Error> {
        Fragment {
            view: self,
            message,
            progress_oob: false,
        }
        .render()
    }

    pub fn render_watched_fragment(&self, message: &str) -> Result<String, askama::Error> {
        Fragment {
            view: self,
            message,
            progress_oob: true,
        }
        .render()
    }

    pub fn render_view_switch(&self) -> Result<String, askama::Error> {
        ViewSwitchFragment {
            view: self,
            message: "",
            progress_oob: false,
        }
        .render()
    }
}

fn shared_episode_parent(items: &[&WatchlistItem]) -> Option<String> {
    let parent = items.get(1)?.parent_title.as_deref().unwrap_or("");
    (!parent.is_empty()
        && items.iter().all(|item| {
            item.media_type == MediaType::Episode && item.parent_title.as_deref() == Some(parent)
        }))
    .then(|| parent.to_owned())
}

pub(self) fn progress_ratio(progress: u64) -> String {
    let clamped = progress.min(100);
    format!("{}.{:02}", clamped / 100, clamped % 100)
}

pub(self) fn focus_query(focus: Option<i64>) -> String {
    focus.map(|id| format!("&focus={id}")).unwrap_or_default()
}

crate::http::tpl!(Page<'a>, "watchlist.html", view: &'a TimelineView, form: &'a WatchlistForm, message: &'a str, nav: crate::features::PrimaryNav, progress_oob: bool);
crate::http::tpl!(Fragment<'a>, "watchlist-queue-fragment.html", view: &'a TimelineView, message: &'a str, progress_oob: bool);
crate::http::tpl!(ViewSwitchFragment<'a>, "watchlist-view-switch.html", view: &'a TimelineView, message: &'a str, progress_oob: bool);
