use super::{Row, TimelineView};
use askama::Template;

impl TimelineView {
    pub(crate) fn render_focus(
        &self,
        previous_focus: Option<i64>,
    ) -> Result<String, askama::Error> {
        FocusFragment {
            view: self,
            previous_focus,
        }
        .render()
    }

    fn focus_rows(&self, previous_focus: &Option<i64>) -> impl Iterator<Item = &Row> {
        let previous_focus =
            previous_focus.or_else(|| self.default_focused_row().map(|row| row.id));
        let focused_id = self.focused_id();
        self.runs
            .iter()
            .flat_map(|run| &run.rows)
            .filter(move |row| Some(row.id) == previous_focus || Some(row.id) == focused_id)
    }
}

#[derive(Template)]
#[template(path = "watchlist-focus-fragment.html")]
struct FocusFragment<'a> {
    view: &'a TimelineView,
    previous_focus: Option<i64>,
}
