//! Feature-owned watchlist detail timeline presentation.
//!
//! Transforms one typed [`WatchlistDetail`] snapshot and typed filter inputs into
//! the page and fragment markup shared by web responses. It has no Axum or
//! database dependency, so behavior is exercised directly from snapshots.

use super::dialog::WatchlistForm;
use super::{ItemOrderMode, MediaType, RemovalLabels, WatchlistDetail, WatchlistItem};
use askama::Template;

const TMDB_POSTER_PREFIX: &str = "https://image.tmdb.org/t/p/w200/";

/// Display filters applied to one detail snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimelineFilters {
    pub query: String,
    pub unwatched: bool,
}

impl TimelineFilters {
    pub fn new(query: impl Into<String>, unwatched: bool) -> Self {
        Self {
            query: query.into(),
            unwatched,
        }
    }

    fn normalized_query(&self) -> String {
        self.query.trim().to_ascii_lowercase()
    }
}

impl Default for TimelineFilters {
    fn default() -> Self {
        Self {
            query: String::new(),
            unwatched: true,
        }
    }
}

/// A detail snapshot rendered as release-year or custom-order timeline runs.
#[derive(Debug)]
pub struct TimelineView {
    id: i64,
    name: String,
    description: String,
    custom: bool,
    progress: u64,
    watched: u64,
    total: u64,
    query: String,
    unwatched: bool,
    runs: Vec<Run>,
    paused: bool,
    form: WatchlistForm,
}

impl TimelineView {
    /// Applies filters to one typed detail snapshot without reordering items.
    pub fn new(detail: &WatchlistDetail, filters: &TimelineFilters) -> Self {
        let list = &detail.watchlist.watchlist;
        let stats = &detail.watchlist.stats;
        let query = filters.normalized_query();
        let custom = list.item_order_mode == ItemOrderMode::Custom;
        let rows: Vec<Row> = detail
            .items
            .iter()
            .filter(|item| item.matches_text(&query))
            .map(|item| Row::from_item(item, custom))
            .collect();
        Self {
            id: list.id,
            name: list.name.clone(),
            description: list.description.clone().unwrap_or_default(),
            custom,
            progress: stats.progress,
            watched: stats.watched_items as u64,
            total: stats.total_items as u64,
            query: filters.query.clone(),
            unwatched: filters.unwatched,
            runs: runs(
                rows,
                list.item_order_mode == ItemOrderMode::Release,
                filters.unwatched,
            ),
            paused: list.paused_at.is_some(),
            form: WatchlistForm::edit(list),
        }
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

    fn render_timeline(&self, message: &str, progress_oob: bool) -> Result<String, askama::Error> {
        Fragment {
            view: self,
            message,
            progress_oob,
        }
        .render()
    }
}

#[derive(Clone, Debug)]
struct Row {
    id: i64,
    title: String,
    parent: String,
    authors: String,
    sequence: String,
    date: String,
    runtime: String,
    year: String,
    watched: bool,
    poster: String,
    media: String,
    media_label: &'static str,
    has_parent: bool,
    remove: RemovalLabels,
    move_parent: &'static str,
}

impl Row {
    fn from_item(item: &WatchlistItem, custom_order: bool) -> Self {
        let raw_date = item.release_date.clone().unwrap_or_default();
        Self {
            id: item.id,
            title: item.title.clone(),
            parent: item.parent_title.clone().unwrap_or_default(),
            authors: authors_label(item),
            sequence: sequence_label(item),
            year: display_year(&raw_date),
            date: format_release_date(&raw_date, custom_order),
            runtime: format_runtime(item.runtime),
            watched: item.is_watched,
            poster: poster(item.poster_path.as_deref().unwrap_or("")),
            media_label: media_label(item.media_type),
            media: item.media_type.as_str().to_owned(),
            has_parent: item.parent_id.as_deref().is_some_and(|id| !id.is_empty()),
            remove: RemovalLabels::for_media_type(item.media_type),
            move_parent: super::move_web::parent_label(item.media_type),
        }
    }
}

#[derive(Debug)]
struct Run {
    year: String,
    heading: bool,
    collapsed: bool,
    rows: Vec<Row>,
}

fn display_year(date: &str) -> String {
    if date.is_empty() {
        "TBA".into()
    } else {
        date.split_once('-').map_or(date, |(year, _)| year).into()
    }
}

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

/// Formats a stored release date the way v1 `formatReleaseDate` does.
fn format_release_date(date: &str, include_year: bool) -> String {
    if date.is_empty() {
        return String::new();
    }
    if let Some((year, month, day)) = parse_ymd(date) {
        let month_name = MONTHS[month as usize - 1];
        let day = day.trim_start_matches('0');
        return if include_year {
            format!("{month_name} {day}, {year}")
        } else {
            format!("{month_name} {day}")
        };
    }
    if let Some((year, month)) = parse_ym(date) {
        let month_name = MONTHS[month as usize - 1];
        return if include_year {
            format!("{month_name} {year}")
        } else {
            month_name.into()
        };
    }
    if date.chars().count() == 4 && date.chars().all(|character| character.is_ascii_digit()) {
        return date.into();
    }
    String::new()
}

fn parse_month(year: &str, month: &str) -> Option<u8> {
    if year.len() != 4 || month.len() != 2 {
        return None;
    }
    month.parse::<u8>().ok().filter(|m| (1..=12).contains(m))
}

fn parse_ymd(date: &str) -> Option<(&str, u8, &str)> {
    let (year, rest) = date.split_once('-')?;
    let (month, day) = rest.split_once('-')?;
    (day.len() == 2).then(|| parse_month(year, month).map(|m| (year, m, day)))?
}

fn parse_ym(date: &str) -> Option<(&str, u8)> {
    let (year, month) = date.split_once('-')?;
    (!month.contains('-')).then(|| parse_month(year, month).map(|m| (year, m)))?
}

fn authors_label(item: &WatchlistItem) -> String {
    if item.media_type != MediaType::Book {
        return String::new();
    }
    item.authors
        .as_ref()
        .filter(|authors| !authors.is_empty())
        .map(|authors| authors.join(", "))
        .unwrap_or_default()
}

fn sequence_label(item: &WatchlistItem) -> String {
    let episode = item.episode.as_deref().unwrap_or("");
    if episode.is_empty() || item.media_type == MediaType::Movie {
        return String::new();
    }
    if item.media_type == MediaType::Comic {
        return format!("Issue #{episode}");
    }
    if item.source == "custom" {
        return episode.into();
    }
    match item.season {
        Some(season) => format!("S{season} E{episode}"),
        None => String::new(),
    }
}

fn format_runtime(minutes: Option<i64>) -> String {
    let Some(minutes) = minutes.filter(|&minutes| minutes > 0) else {
        return String::new();
    };
    let hours = minutes / 60;
    let remainder = minutes % 60;
    if hours > 0 {
        format!("{hours}h {remainder}m")
    } else {
        format!("{remainder}m")
    }
}

fn media_label(media_type: MediaType) -> &'static str {
    match media_type {
        MediaType::Movie => "Movie",
        MediaType::Game => "Game",
        MediaType::Book => "Book",
        MediaType::Comic => "Comic",
        MediaType::Episode | MediaType::Anime | MediaType::Manga => "",
    }
}

fn poster(path: &str) -> String {
    super::poster::poster_url(path, TMDB_POSTER_PREFIX)
}

/// Splits adjacent rows on watched state, and on release year in release mode.
fn runs(rows: Vec<Row>, release_mode: bool, unwatched: bool) -> Vec<Run> {
    let mut rows = rows.into_iter().peekable();
    let mut groups = Vec::new();
    while let Some(first) = rows.next() {
        let watched = first.watched;
        let year = first.year.clone();
        let mut chunk = vec![first];
        while let Some(next) =
            rows.next_if(|row| row.watched == watched && (!release_mode || row.year == year))
        {
            chunk.push(next);
        }
        let heading = release_mode
            && groups
                .last()
                .is_none_or(|previous: &Run| previous.year != year);
        groups.push(Run {
            year,
            heading,
            collapsed: unwatched && watched,
            rows: chunk,
        });
    }
    groups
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
#[template(path = "timeline.html")]
struct Fragment<'a> {
    view: &'a TimelineView,
    message: &'a str,
    progress_oob: bool,
}
