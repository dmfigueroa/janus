use super::super::format::{display_year, format_count};
use super::super::{
    ItemOrderMode, WatchlistDetail, WatchlistItem, WatchlistRecord, WatchlistSnapshot,
};
use super::{Row, TimelineMode, TimelineView};
use askama::Template;

#[derive(Debug)]
pub(super) struct Run {
    pub(super) year: String,
    pub(super) heading: bool,
    pub(super) kind: RunKind,
}

#[derive(Debug)]
pub(super) enum RunKind {
    Visible(Vec<Row>),
    Watched(WatchedRun),
}

#[derive(Debug)]
pub(super) struct WatchedRun {
    pub(super) first_id: i64,
    pub(super) item_ids: Vec<i64>,
    pub(super) rows: Option<Vec<Row>>,
}

impl Run {
    pub(super) fn is_watched(&self) -> bool {
        matches!(self.kind, RunKind::Watched(_))
    }

    pub(super) fn is_open(&self) -> bool {
        matches!(
            self.kind,
            RunKind::Watched(WatchedRun { rows: Some(_), .. })
        )
    }

    pub(super) fn is_lazy(&self) -> bool {
        matches!(self.kind, RunKind::Watched(WatchedRun { rows: None, .. }))
    }

    pub(super) fn first_id(&self) -> i64 {
        match &self.kind {
            RunKind::Watched(watched) => watched.first_id,
            RunKind::Visible(rows) => rows.first().map_or(0, |row| row.id),
        }
    }

    pub(super) fn item_count(&self) -> usize {
        match &self.kind {
            RunKind::Visible(rows) => rows.len(),
            RunKind::Watched(watched) => watched.item_ids.len(),
        }
    }

    pub(super) fn count_label(&self) -> String {
        format_count(self.item_count())
    }

    pub(super) fn item_ids_csv(&self) -> String {
        match &self.kind {
            RunKind::Watched(watched) => watched
                .item_ids
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join(","),
            RunKind::Visible(_) => String::new(),
        }
    }

    pub(super) fn rows(&self) -> &[Row] {
        match &self.kind {
            RunKind::Visible(rows) => rows,
            RunKind::Watched(watched) => watched.rows.as_deref().unwrap_or(&[]),
        }
    }

    pub(super) fn visible_rows(&self) -> &[Row] {
        match &self.kind {
            RunKind::Visible(rows) => rows,
            RunKind::Watched(_) => &[],
        }
    }
}

struct ItemGroup<'a> {
    year: String,
    watched: bool,
    items: Vec<&'a WatchlistItem>,
}

/// Splits adjacent items on watched state, and on release year in release mode.
fn group_items<'a>(items: &[&'a WatchlistItem], release_mode: bool) -> Vec<ItemGroup<'a>> {
    let mut iter = items.iter().copied().peekable();
    let mut groups = Vec::new();
    while let Some(first) = iter.next() {
        let watched = first.is_watched;
        let year = item_year(first);
        let mut chunk = vec![first];
        while let Some(next) = iter.next_if(|item| {
            item.is_watched == watched && (!release_mode || item_year(item) == year)
        }) {
            chunk.push(next);
        }
        groups.push(ItemGroup {
            year,
            watched,
            items: chunk,
        });
    }
    groups
}

fn item_year(item: &WatchlistItem) -> String {
    display_year(item.release_date.as_deref().unwrap_or(""))
}

pub(super) fn build_runs(
    items: &[&WatchlistItem],
    custom: bool,
    unwatched: bool,
    expanded_item_ids: &[i64],
) -> Vec<Run> {
    let release_mode = !custom;
    let mut runs = Vec::new();
    for group in group_items(items, release_mode) {
        let heading = release_mode
            && runs
                .last()
                .is_none_or(|previous: &Run| previous.year != group.year);
        let kind = if unwatched && group.watched {
            let item_ids: Vec<i64> = group.items.iter().map(|item| item.id).collect();
            let first_id = item_ids.first().copied().unwrap_or(0);
            let eager = item_ids.iter().any(|id| expanded_item_ids.contains(id));
            let rows = eager.then(|| {
                group
                    .items
                    .iter()
                    .map(|item| Row::from_item(item, custom))
                    .collect()
            });
            RunKind::Watched(WatchedRun {
                first_id,
                item_ids,
                rows,
            })
        } else {
            RunKind::Visible(
                group
                    .items
                    .iter()
                    .map(|item| Row::from_item(item, custom))
                    .collect(),
            )
        };
        runs.push(Run {
            year: group.year,
            heading,
            kind,
        });
    }
    runs
}

struct WatchedRunView<'a> {
    id: i64,
    custom: bool,
    query: &'a str,
    unwatched: bool,
    mode: TimelineMode,
    rows: Vec<Row>,
}

impl WatchedRunView<'_> {
    fn next_row(&self) -> Option<&Row> {
        None
    }

    fn focused_id(&self) -> Option<i64> {
        None
    }

    fn is_reel(&self) -> bool {
        self.mode.is_reel()
    }
}

#[derive(Template)]
#[template(path = "timeline-watched-run.html")]
struct WatchedRunTemplate<'a> {
    view: WatchedRunView<'a>,
}

impl TimelineView {
    /// Renders only the `<article>` rows for the collapsed watched run containing `start_item_id`.
    ///
    /// # Errors
    ///
    /// Returns [`askama::Error`] when the template cannot be rendered.
    pub fn render_watched_run(
        detail: &WatchlistDetail,
        query: &str,
        start_item_id: i64,
        mode: TimelineMode,
    ) -> Result<Option<String>, askama::Error> {
        Self::render_watched_run_parts(
            &detail.watchlist.watchlist,
            &detail.items,
            query,
            start_item_id,
            mode,
        )
    }

    pub(crate) fn render_watched_run_snapshot(
        snapshot: &WatchlistSnapshot,
        query: &str,
        start_item_id: i64,
        mode: TimelineMode,
    ) -> Result<Option<String>, askama::Error> {
        Self::render_watched_run_parts(
            &snapshot.watchlist.watchlist,
            &snapshot.items,
            query,
            start_item_id,
            mode,
        )
    }

    fn render_watched_run_parts(
        list: &WatchlistRecord,
        items: &[WatchlistItem],
        query: &str,
        start_item_id: i64,
        mode: TimelineMode,
    ) -> Result<Option<String>, askama::Error> {
        let custom = list.item_order_mode == ItemOrderMode::Custom;
        let normalized_query = query.trim().to_ascii_lowercase();
        let filtered: Vec<&WatchlistItem> = items
            .iter()
            .filter(|item| item.matches_text(&normalized_query))
            .collect();
        let Some(group) = group_items(&filtered, !custom)
            .into_iter()
            .find(|group| group.watched && group.items.iter().any(|item| item.id == start_item_id))
        else {
            return Ok(None);
        };
        let rows = group
            .items
            .iter()
            .map(|item| Row::from_item(item, custom))
            .collect();
        let view = WatchedRunView {
            id: list.id,
            custom,
            query,
            unwatched: true,
            mode,
            rows,
        };
        WatchedRunTemplate { view }.render().map(Some)
    }
}
