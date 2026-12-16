use super::super::FocusSnapshot;
use super::{Row, TimelineFilters, TimelineView};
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

impl TimelineView {
    pub(crate) fn render_focus_snapshot(
        snapshot: &FocusSnapshot,
        filters: &TimelineFilters,
        previous_focus: Option<i64>,
    ) -> Result<String, askama::Error> {
        let focused = snapshot
            .requested
            .as_ref()
            .map(|item| Row::from_item(item, snapshot.custom_order, false));
        let default_focused = snapshot
            .default_focused
            .as_ref()
            .map(|item| Row::from_item(item, snapshot.custom_order, false));
        let previous = snapshot
            .previous
            .as_ref()
            .map(|item| Row::from_item(item, snapshot.custom_order, false))
            .or_else(|| {
                previous_focus
                    .is_none()
                    .then(|| default_focused.clone())
                    .flatten()
            });
        let focus = focused.as_ref().map(|row| row.id);
        let active_focused = focused.as_ref().or(default_focused.as_ref());

        let mut pick_rows = Vec::with_capacity(2);
        if let Some(previous_row) = previous {
            pick_rows.push(previous_row);
        }
        if let Some(active_row) = active_focused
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
}

#[derive(Template)]
#[template(path = "watchlist-focus-fragment.html")]
struct FocusFragment<'a> {
    view: &'a FocusView<'a>,
    previous_focus: Option<i64>,
}
