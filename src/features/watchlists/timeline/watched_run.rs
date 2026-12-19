use super::super::{ItemOrderMode, WatchlistDetail, WatchlistItem, WatchlistRecord};
use super::runs::{ABOVE_THE_FOLD_ROWS, group_items};
use super::{Row, TimelineMode, TimelineView};
use askama::Template;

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

    pub(crate) fn render_watched_run_slice(
        slice: &super::super::timeline_load::WatchedRunSlice,
        query: &str,
        mode: TimelineMode,
    ) -> Result<Option<String>, askama::Error> {
        if slice.items.is_empty() {
            return Ok(None);
        }
        let custom = slice.watchlist.item_order_mode == ItemOrderMode::Custom;
        let rows = slice
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| Row::from_item(item, custom, index >= ABOVE_THE_FOLD_ROWS))
            .collect();
        let view = WatchedRunView {
            id: slice.watchlist.id,
            custom,
            query,
            unwatched: true,
            mode,
            rows,
        };
        WatchedRunTemplate { view }.render().map(Some)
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
            .enumerate()
            .map(|(index, item)| Row::from_item(item, custom, index >= ABOVE_THE_FOLD_ROWS))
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
