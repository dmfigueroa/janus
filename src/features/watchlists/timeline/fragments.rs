use super::super::timeline_load::WatchedRunSlice;
use super::super::{FocusSnapshot, ItemOrderMode, WatchlistDetail, WatchlistItem};
use super::runs::{ABOVE_THE_FOLD_ROWS, group_items};
use super::span::{GroupingMode, WatchedSpan, item_year_str};
use super::{Row, TimelineFilters, TimelineMode, TimelineView};
use askama::Template;

struct FocusView<'a> {
    id: i64,
    query: &'a str,
    unwatched: bool,
    focus: Option<i64>,
    focused: Option<Row>,
    default_focused: Option<Row>,
    pick_rows: Vec<Row>,
}

impl FocusView<'_> {
    fn focused_row(&self) -> Option<&Row> {
        self.focused.as_ref().or(self.default_focused.as_ref())
    }

    fn default_focused_row(&self) -> Option<&Row> {
        self.default_focused.as_ref()
    }

    fn focused_id(&self) -> Option<i64> {
        self.focused_row().map(|row| row.id)
    }

    fn focus_query(&self) -> String {
        self.focus
            .map(|id| format!("&focus={id}"))
            .unwrap_or_default()
    }

    fn focus_rows(&self, _previous_focus: &Option<i64>) -> impl Iterator<Item = &Row> {
        self.pick_rows.iter()
    }
}

#[derive(Template)]
#[template(path = "watchlist-focus-fragment.html")]
struct FocusFragment<'a> {
    view: &'a FocusView<'a>,
    previous_focus: Option<i64>,
}

struct WatchedRunView<'a> {
    id: i64,
    custom: bool,
    query: &'a str,
    unwatched: bool,
    mode: TimelineMode,
    span: Option<WatchedSpan>,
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
    pub(crate) fn render_focus_snapshot(
        snapshot: &FocusSnapshot,
        filters: &TimelineFilters,
        previous_focus: Option<i64>,
    ) -> Result<String, askama::Error> {
        let to_row = |item| Row::from_item(item, snapshot.custom_order, false);
        let focused = snapshot.requested.as_ref().map(to_row);
        let default_focused = snapshot.default_focused.as_ref().map(to_row);
        let previous = snapshot.previous.as_ref().map(to_row).or_else(|| {
            previous_focus
                .is_none()
                .then(|| default_focused.clone())
                .flatten()
        });
        let focus = focused.as_ref().map(|row| row.id);
        let mut pick_rows = Vec::with_capacity(2);
        if let Some(previous_row) = previous {
            pick_rows.push(previous_row);
        }
        if let Some(active_row) = focused.as_ref().or(default_focused.as_ref())
            && pick_rows.iter().all(|row| row.id != active_row.id)
        {
            pick_rows.push(active_row.clone());
        }
        let view = FocusView {
            id: snapshot.watchlist_id,
            query: &filters.query,
            unwatched: filters.unwatched,
            focus,
            focused,
            default_focused,
            pick_rows,
        };
        FocusFragment {
            view: &view,
            previous_focus,
        }
        .render()
    }

    pub fn render_watched_run(
        detail: &WatchlistDetail,
        query: &str,
        start_item_id: i64,
        mode: TimelineMode,
    ) -> Result<Option<String>, askama::Error> {
        let list = &detail.watchlist.watchlist;
        let custom = list.item_order_mode == ItemOrderMode::Custom;
        let normalized_query = query.trim().to_ascii_lowercase();
        let filtered: Vec<&WatchlistItem> = detail
            .items
            .iter()
            .filter(|item| item.matches_text(&normalized_query))
            .collect();
        let groups = group_items(&filtered, GroupingMode::from_view(custom, true));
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
        render_watched_run_items(
            list.id,
            custom,
            &groups[index].items,
            prev_year,
            next_year,
            query,
            mode,
        )
    }

    pub(crate) fn render_watched_run_slice(
        slice: &WatchedRunSlice,
        query: &str,
        mode: TimelineMode,
    ) -> Result<Option<String>, askama::Error> {
        if slice.items.is_empty() {
            return Ok(None);
        }
        let custom = slice.watchlist.item_order_mode == ItemOrderMode::Custom;
        let refs: Vec<&WatchlistItem> = slice.items.iter().collect();
        render_watched_run_items(
            slice.watchlist.id,
            custom,
            &refs,
            slice.prev_year.as_deref(),
            slice.next_year.as_deref(),
            query,
            mode,
        )
    }
}

fn render_watched_run_items(
    id: i64,
    custom: bool,
    items: &[&WatchlistItem],
    prev_year: Option<&str>,
    next_year: Option<&str>,
    query: &str,
    mode: TimelineMode,
) -> Result<Option<String>, askama::Error> {
    let span = (!custom)
        .then(|| WatchedSpan::try_standalone(items, prev_year, next_year))
        .flatten();
    let rows = items
        .iter()
        .enumerate()
        .map(|(index, item)| Row::from_item(item, custom, index >= ABOVE_THE_FOLD_ROWS))
        .collect();
    WatchedRunTemplate {
        view: WatchedRunView {
            id,
            custom,
            query,
            unwatched: true,
            mode,
            span,
            rows,
        },
    }
    .render()
    .map(Some)
}
