//! Feature-owned watchlist detail timeline presentation.
//!
//! Transforms one typed [`WatchlistDetail`] snapshot and typed filter inputs into
//! the page and fragment markup shared by web responses. It has no Axum or
//! database dependency, so behavior is exercised directly from snapshots.

mod chunk;
mod details;
mod focus;
mod mode;
mod row;
mod runs;
mod span;
mod watched_patch;
mod watched_run;

pub(super) const INITIAL_ROWS: usize = 25;
pub(super) use chunk::CHUNK_SIZE;
pub(super) use span::previous_chunk_ends_in_year_group;

pub use mode::{TimelineFilters, TimelineMode};

use super::dialog::WatchlistForm;
use super::format::format_count;
use super::{
    ItemOrderMode, MediaType, WatchlistDetail, WatchlistItem, WatchlistSnapshot, WatchlistSummary,
};
use askama::Template;
use row::{Row, poster};
use runs::{ReleaseSection, Run, TimelineSections};

/// A detail snapshot rendered as release-year or custom-order timeline runs.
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
        let clamped = self.progress.min(100);
        format!("{}.{:02}", clamped / 100, clamped % 100)
    }

    /// Applies filters to one typed detail snapshot without reordering items.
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
        let mut eager_ids =
            Vec::with_capacity(expanded_item_ids.len() + usize::from(focus.is_some()));
        eager_ids.extend_from_slice(expanded_item_ids);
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

    /// Renders the full detail page with an empty status message.
    ///
    /// # Errors
    ///
    /// Returns [`askama::Error`] when a template cannot be rendered.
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

    /// Renders the timeline fragment, such as a reorder response.
    ///
    /// # Errors
    ///
    /// Returns [`askama::Error`] when the template cannot be rendered.
    pub fn render_fragment(&self, message: &str) -> Result<String, askama::Error> {
        self.render_timeline(message, false)
    }

    /// Renders the timeline fragment and an out-of-band progress replacement.
    ///
    /// # Errors
    ///
    /// Returns [`askama::Error`] when the template cannot be rendered.
    pub fn render_watched_fragment(&self, message: &str) -> Result<String, askama::Error> {
        self.render_timeline(message, true)
    }

    pub fn render_view_switch(&self) -> Result<String, askama::Error> {
        ViewSwitchFragment {
            view: self,
            message: "",
            progress_oob: false,
        }
        .render()
    }

    fn render_timeline(&self, message: &str, progress_oob: bool) -> Result<String, askama::Error> {
        Fragment {
            view: self,
            message,
            progress_oob,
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

#[derive(Template)]
#[template(path = "watchlist.html")]
struct Page<'a> {
    view: &'a TimelineView,
    form: &'a WatchlistForm,
    message: &'a str,
    nav: crate::features::PrimaryNav,
    progress_oob: bool,
}

#[derive(Template)]
#[template(path = "watchlist-queue-fragment.html")]
struct Fragment<'a> {
    view: &'a TimelineView,
    message: &'a str,
    progress_oob: bool,
}

#[derive(Template)]
#[template(path = "watchlist-view-switch.html")]
struct ViewSwitchFragment<'a> {
    view: &'a TimelineView,
    message: &'a str,
    progress_oob: bool,
}
