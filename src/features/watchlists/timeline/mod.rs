//! Feature-owned watchlist detail timeline presentation.

mod fragments;
mod runs;

pub(super) const INITIAL_ROWS: usize = 25;

use super::dialog::WatchlistForm;
use super::format::*;
use super::window::TimelineWindow;
use super::{ItemOrderMode, MediaType, WatchlistDetail, WatchlistItem, WatchlistSummary, summary};
use askama::Template;
pub(super) use fragments::CHUNK_SIZE;
pub(super) use runs::{CollapsedRunSummary, MAX_INLINE_WATCHED_RUN_IDS, WindowEntry};
use runs::{ReleaseSection, Run, TimelineSections};
use serde::Deserialize;

macro_rules! progress_helpers {
    () => {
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
    };
}

pub(super) use progress_helpers;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TimelineMode {
    #[default]
    Index,
    Reel,
}

impl TimelineMode {
    pub const fn as_str(self) -> &'static str {
        if self.is_reel() { "reel" } else { "index" }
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
        Self { query: query.into(), unwatched, focus: None, mode: TimelineMode::Index }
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

#[derive(Clone, Debug)]
pub(super) struct Row {
    pub(super) id: i64,
    pub(super) title: String,
    pub(super) parent: String,
    pub(super) authors: String,
    pub(super) authors_full: String,
    pub(super) sequence: String,
    pub(super) date: String,
    pub(super) year: String,
    pub(super) runtime: String,
    pub(super) watched: bool,
    pub(super) poster: String,
    pub(super) media: String,
    pub(super) media_label: &'static str,
    pub(super) deferred: bool,
    pub(super) inline_details: Option<Box<ItemDetailsView>>,
}

impl Row {
    pub(super) fn same_year(&self, other: &Self) -> bool {
        self.year == other.year
    }

    pub(super) fn numeric_sequence(&self) -> bool {
        self.sequence.bytes().all(|byte| byte.is_ascii_digit())
    }

    pub(super) fn is_focused(&self, id: &Option<i64>) -> bool {
        Some(self.id) == *id
    }

    pub(super) fn is_up_next(&self, next_row: &Option<&Self>) -> bool {
        !self.watched && next_row.is_some_and(|next| next.id == self.id)
    }

    pub(super) fn article_classes(&self, reel: bool, next_row: &Option<&Self>) -> String {
        [
            self.watched.then_some("is-watched"),
            self.is_up_next(next_row).then_some("is-up-next"),
            (reel && self.media != "episode" && !self.poster.is_empty()).then_some("has-poster"),
            self.deferred.then_some("is-deferred"),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
    }

    pub(super) fn from_item(item: &WatchlistItem, custom_order: bool, deferred: bool) -> Self {
        let raw_date = item.release_date.as_deref().unwrap_or("");
        let (authors, authors_full) = if matches!(item.media_type, MediaType::Book | MediaType::Manga) {
            item.authors.as_deref().map(format_authors).unwrap_or_default()
        } else {
            (String::new(), String::new())
        };
        let episode = item.episode.as_deref().unwrap_or("");
        let sequence = if episode.is_empty() || item.media_type == MediaType::Movie {
            String::new()
        } else if item.media_type == MediaType::Comic {
            format!("Issue #{episode}")
        } else if item.source == "custom" {
            episode.into()
        } else {
            item.season.map(|season| format!("S{season} E{episode}")).unwrap_or_default()
        };
        let media_label = match item.media_type {
            MediaType::Movie => "Movie",
            MediaType::Game => "Game",
            MediaType::Book => "Book",
            MediaType::Comic => "Comic",
            MediaType::Episode | MediaType::Anime | MediaType::Manga => "",
        };
        Self {
            id: item.id,
            title: item.title.clone(),
            parent: item.parent_title.clone().unwrap_or_default(),
            authors,
            authors_full,
            sequence,
            date: format_release_date(raw_date, custom_order),
            year: display_year(raw_date),
            runtime: format_runtime(item.runtime),
            watched: item.is_watched,
            poster: poster(item.poster_path.as_deref().unwrap_or("")),
            media_label,
            media: item.media_type.as_str().to_owned(),
            deferred,
            inline_details: None,
        }
    }
}

const COVER_POSTER_BASE: &str = "https://image.tmdb.org/t/p/w500/";

fn poster(path: &str) -> String {
    super::poster_url(path, "https://image.tmdb.org/t/p/w200/")
}

fn cover_poster(path: &str) -> String {
    super::poster_url(path, COVER_POSTER_BASE)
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
    cover_poster: Option<String>,
    next_after: Option<i64>,
    continues_year: bool,
    shared_episode_parent: Option<String>,
    focus: Option<i64>,
    paused: bool,
    form: WatchlistForm,
}

impl TimelineView {
    progress_helpers!();

    pub fn new(detail: &WatchlistDetail, filters: &TimelineFilters) -> Self {
        Self::from_parts(&detail.watchlist, &detail.items, filters, &[], None)
    }

    pub(crate) fn from_window(window: &TimelineWindow, filters: &TimelineFilters, open_first: bool) -> Self {
        let list = &window.watchlist;
        let custom = list.item_order_mode == ItemOrderMode::Custom;
        let description = list.description.clone().unwrap_or_default();
        let description_expandable = description.chars().count() > 220 || description.lines().count() > 3;
        let focus = window.focus_exists.then_some(filters.focus).flatten();
        let mut sections = runs::build_sections_from_window(&window.entries, custom);
        let cover_poster =
            attach_inline_cover(&mut sections, window.default_focused.as_ref(), filters.mode, open_first);
        Self {
            id: list.id,
            name: list.name.clone(),
            description,
            description_expandable,
            custom,
            progress: summary::progress(window.counts.total_items, window.counts.watched_items),
            watched: window.counts.watched_items,
            total: window.counts.total_items,
            query: filters.query.clone(),
            unwatched: filters.unwatched,
            mode: filters.mode,
            default_focus: window.default_focused.as_ref().map(|item| Row::from_item(item, custom, false)),
            cover_poster,
            next_after: window.next_after,
            continues_year: window.continues_year,
            sections,
            shared_episode_parent: window.shared_episode_parent.clone(),
            focus,
            paused: list.paused_at.is_some(),
            form: WatchlistForm::edit(list),
        }
    }

    pub(super) fn is_cover_row(&self, row: &Row) -> bool {
        self.default_focus.as_ref().is_some_and(|focus| focus.id == row.id)
    }

    fn from_parts(
        summary: &WatchlistSummary,

        items: &[WatchlistItem],

        filters: &TimelineFilters,

        expanded_item_ids: &[i64],

        after: Option<i64>,
    ) -> Self {
        let (list, stats) = (&summary.watchlist, &summary.stats);
        let (query, custom) = (filters.normalized_query(), list.item_order_mode == ItemOrderMode::Custom);
        let description = list.description.clone().unwrap_or_default();
        let description_expandable = description.chars().count() > 220 || description.lines().count() > 3;
        let filtered: Vec<&WatchlistItem> = items.iter().filter(|item| item.matches_text(&query)).collect();
        let focus = filters.focus.filter(|id| filtered.iter().any(|item| item.id == *id));
        let mut eager_ids = expanded_item_ids.to_vec();
        if let Some(focused_id) = focus {
            eager_ids.push(focused_id);
        }
        let default_item =
            filtered.iter().find(|item| !item.is_watched).or_else(|| filtered.first().filter(|_| !filters.unwatched));
        let default_focus = default_item.map(|item| Row::from_item(item, custom, false));
        let chunk = fragments::window(&filtered, filters.unwatched, &eager_ids, after);
        let mut sections = runs::build_sections(chunk.items, custom, filters.unwatched, &eager_ids);
        let cover_poster = if after.is_none() {
            attach_inline_cover(&mut sections, default_item.copied(), filters.mode, false)
        } else {
            None
        };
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
            cover_poster,
            next_after: chunk.next_after,
            continues_year: chunk.continues_year,
            sections,
            shared_episode_parent: shared_episode_parent(&filtered),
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

    pub fn cover_poster(&self) -> Option<&str> {
        self.cover_poster.as_deref()
    }

    fn shared_episode_parent(&self) -> Option<&str> {
        self.shared_episode_parent.as_deref()
    }

    fn focused_row(&self) -> Option<&Row> {
        self.focus.and_then(|id| self.sections.find_row(|row| row.id == id)).or_else(|| self.default_focused_row())
    }

    fn default_focused_row(&self) -> Option<&Row> {
        self.default_focus.as_ref()
    }

    fn focused_id(&self) -> Option<i64> {
        self.focus.or_else(|| self.default_focused_row().map(|row| row.id))
    }

    fn focus_query(&self) -> String {
        focus_query(self.focus)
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
        Fragment { view: self, message, progress_oob: false }.render()
    }

    pub fn render_watched_fragment(&self, message: &str) -> Result<String, askama::Error> {
        Fragment { view: self, message, progress_oob: true }.render()
    }

    pub fn render_view_switch(&self) -> Result<String, askama::Error> {
        ViewSwitchFragment { view: self, message: "", progress_oob: false }.render()
    }

    pub fn render_item_details(item: &WatchlistItem) -> Result<String, askama::Error> {
        ItemDetailsTemplate { item: ItemDetailsView::from_item(item, false, false) }.render()
    }
}

fn attach_inline_cover(
    sections: &mut TimelineSections,
    default_item: Option<&WatchlistItem>,
    mode: TimelineMode,
    open_first: bool,
) -> Option<String> {
    let item = default_item?;
    if !mode.is_reel()
        && let Some(row) = sections.find_row_mut(item.id)
    {
        row.inline_details = Some(Box::new(ItemDetailsView::from_item(item, true, open_first)));
    }
    let url = cover_poster(item.poster_path.as_deref().unwrap_or(""));
    (!url.is_empty()).then_some(url)
}

fn shared_episode_parent(items: &[&WatchlistItem]) -> Option<String> {
    let parent = items.get(1)?.parent_title.as_deref().unwrap_or("");
    (!parent.is_empty()
        && items
            .iter()
            .all(|item| item.media_type == MediaType::Episode && item.parent_title.as_deref() == Some(parent)))
    .then(|| parent.to_owned())
}

fn progress_ratio(progress: u64) -> String {
    let clamped = progress.min(100);
    format!("{}.{:02}", clamped / 100, clamped % 100)
}

fn focus_query(focus: Option<i64>) -> String {
    focus.map(|id| format!("&focus={id}")).unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DetailField {
    pub(super) label: &'static str,
    pub(super) value: String,
    pub(super) wide: bool,
}

#[derive(Clone, Debug)]
pub(super) struct ItemDetailsView {
    pub(super) media: &'static str,
    pub(super) poster: String,
    pub(super) priority: bool,
    pub(super) open: bool,
    pub(super) details: Vec<DetailField>,
}

impl ItemDetailsView {
    fn from_item(item: &WatchlistItem, priority: bool, open: bool) -> Self {
        let raw_poster = item.poster_path.as_deref().unwrap_or("");
        Self {
            media: item.media_type.as_str(),
            poster: if priority { cover_poster(raw_poster) } else { poster(raw_poster) },
            priority,
            open,
            details: fields_for_item(item),
        }
    }
}

fn fields_for_item(item: &WatchlistItem) -> Vec<DetailField> {
    use MediaType::*;
    let (type_label, parent_label, release_label) = match item.media_type {
        Movie => ("Movie", "Series", "Released"),
        Episode => ("Episode", "Series", "Aired"),
        Game => ("Game", "Series", "Released"),
        Book => ("Book", "Series", "Published"),
        Comic => ("Comic", "Volume", "Published"),
        Anime => ("Anime", "Series", "Aired"),
        Manga => ("Manga", "Series", "Published"),
    };
    let mut fields = Vec::new();
    let mut push = |label: &'static str, value: String, wide: bool| fields.push(DetailField { label, value, wide });
    if let Some(parent_title) = item.parent_title.as_deref().map(str::trim).filter(|value| !value.is_empty()) {
        push(parent_label, parent_title.to_owned(), true);
    }
    if let Some(authors) = item.authors.as_deref().filter(|authors| !authors.is_empty()) {
        push(if authors.len() == 1 { "Author" } else { "Authors" }, authors.join(", "), true);
    }
    push("Type", type_label.to_owned(), false);
    let episode = item.episode.as_deref().map(str::trim).filter(|value| !value.is_empty());
    let sequence = match item.media_type {
        Episode | Anime => match (item.season, episode) {
            (Some(season), Some(episode)) => Some(("Episode", format!("Season {season}, Episode {episode}"))),
            (None, Some(episode)) if episode.bytes().all(|byte| byte.is_ascii_digit()) => {
                Some(("Episode", format!("Episode {episode}")))
            }
            (None, Some(episode)) => Some(("Episode", episode.to_owned())),
            (Some(season), None) => Some(("Episode", format!("Season {season}"))),
            (None, None) => None,
        },
        Comic => episode.map(|episode| ("Issue", format!("#{episode}"))),
        Manga => episode.map(|episode| ("Chapter", episode.to_owned())),
        _ => None,
    };
    if let Some((label, value)) = sequence {
        push(label, value, false);
    }
    if let Some(date) =
        item.release_date.as_deref().map(|raw| format_release_date(raw.trim(), true)).filter(|value| !value.is_empty())
    {
        push(release_label, date, false);
    }
    let runtime = format_runtime(item.runtime);
    if !runtime.is_empty() {
        push("Runtime", runtime, false);
    }
    if let Some(rating) = item.vote_average.filter(|rating| rating.is_finite() && *rating > 0.0) {
        push("Rating", format!("{rating:.1} / 10"), false);
    }
    let source = item.source.trim();
    if !source.is_empty() {
        let label = match source {
            "tmdb" => "TMDB",
            "google_books" => "Google Books",
            "rawg" => "RAWG",
            "comicvine" => "ComicVine",
            "custom" => "Custom",
            "anilist" => "AniList",
            "jikan" | "mal" => "MyAnimeList",
            other => other,
        };
        push("Source", label.to_owned(), false);
    }
    if let Some(added_date) = format_timestamp_date(&item.added_at) {
        push("Added", added_date, false);
    }
    fields
}

crate::http::tpl!(Page<'a>, "watchlist.html", view: &'a TimelineView, form: &'a WatchlistForm, message: &'a str, nav: crate::features::PrimaryNav, progress_oob: bool);

crate::http::tpl!(Fragment<'a>, "watchlist-queue-fragment.html", view: &'a TimelineView, message: &'a str, progress_oob: bool);

crate::http::tpl!(ViewSwitchFragment<'a>, "watchlist-view-switch.html", view: &'a TimelineView, message: &'a str, progress_oob: bool);

crate::http::tpl!(ItemDetailsTemplate, "timeline-item-details.html", item: ItemDetailsView);
