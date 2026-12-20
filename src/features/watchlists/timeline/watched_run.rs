use super::super::{ItemOrderMode, WatchlistDetail, WatchlistItem, WatchlistRecord};
use super::runs::{ABOVE_THE_FOLD_ROWS, group_items};
use super::span::{
    COLLAPSE_FOOTER_MIN_ITEMS, WatchedSubGroup, build_watched_sub_groups, is_standalone_span,
    item_year_str, span_metadata,
};
use super::{Row, TimelineMode, TimelineView};
use askama::Template;

enum WatchedRunContent {
    Rows(Vec<Row>),
    Span {
        range_label: String,
        has_collapse_footer: bool,
        sub_groups: Vec<WatchedSubGroup>,
    },
}

struct WatchedRunView<'a> {
    id: i64,
    custom: bool,
    query: &'a str,
    unwatched: bool,
    mode: TimelineMode,
    content: WatchedRunContent,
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

    fn is_span(&self) -> bool {
        matches!(self.content, WatchedRunContent::Span { .. })
    }

    fn rows(&self) -> &[Row] {
        match &self.content {
            WatchedRunContent::Rows(rows) => rows,
            WatchedRunContent::Span { .. } => &[],
        }
    }

    fn sub_groups(&self) -> &[WatchedSubGroup] {
        match &self.content {
            WatchedRunContent::Span { sub_groups, .. } => sub_groups,
            WatchedRunContent::Rows(_) => &[],
        }
    }

    fn range_label(&self) -> &str {
        match &self.content {
            WatchedRunContent::Span { range_label, .. } => range_label,
            WatchedRunContent::Rows(_) => "",
        }
    }

    fn has_collapse_footer(&self) -> bool {
        matches!(
            self.content,
            WatchedRunContent::Span {
                has_collapse_footer: true,
                ..
            }
        )
    }
}

#[derive(Template)]
#[template(path = "timeline-watched-run.html")]
struct WatchedRunTemplate<'a> {
    view: WatchedRunView<'a>,
}

impl TimelineView {
    /// Renders only the expanded body for the collapsed watched run containing `start_item_id`.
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
        let item_refs: Vec<&WatchlistItem> = slice.items.iter().collect();
        let content = build_watched_run_content(
            &item_refs,
            custom,
            slice.prev_year.as_deref(),
            slice.next_year.as_deref(),
        );
        let view = WatchedRunView {
            id: slice.watchlist.id,
            custom,
            query,
            unwatched: true,
            mode,
            content,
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
        let groups = group_items(&filtered, !custom);
        let Some(index) = groups.iter().position(|group| {
            group.watched && group.items.iter().any(|item| item.id == start_item_id)
        }) else {
            return Ok(None);
        };
        let prev_year = index
            .checked_sub(1)
            .and_then(|previous| groups[previous].items.last())
            .map(|item| item_year_str(item));
        let next_year = groups
            .get(index + 1)
            .and_then(|next| next.items.first())
            .map(|item| item_year_str(item));
        let content = build_watched_run_content(&groups[index].items, custom, prev_year, next_year);
        let view = WatchedRunView {
            id: list.id,
            custom,
            query,
            unwatched: true,
            mode,
            content,
        };
        WatchedRunTemplate { view }.render().map(Some)
    }
}

fn build_watched_run_content(
    items: &[&WatchlistItem],
    custom: bool,
    prev_year: Option<&str>,
    next_year: Option<&str>,
) -> WatchedRunContent {
    if !custom {
        let first_year = items.first().map_or("", |item| item_year_str(item));
        let last_year = items.last().map_or("", |item| item_year_str(item));
        if is_standalone_span(first_year, last_year, prev_year, next_year) {
            let meta = span_metadata(items);
            let continues_below = next_year == Some(last_year);
            let mut rendered_rows = 0;
            let sub_groups =
                build_watched_sub_groups(items, continues_below, false, &mut rendered_rows);
            return WatchedRunContent::Span {
                range_label: meta.range_label,
                has_collapse_footer: items.len() >= COLLAPSE_FOOTER_MIN_ITEMS,
                sub_groups,
            };
        }
    }
    let rows = items
        .iter()
        .enumerate()
        .map(|(index, item)| Row::from_item(item, custom, index >= ABOVE_THE_FOLD_ROWS))
        .collect();
    WatchedRunContent::Rows(rows)
}
