use super::super::format::format_count;
use super::super::{PatchEdit, SurgicalWatchedSnapshot, WatchedRunItems};
use super::runs::{ReleaseSection, Run, WatchedRun};
use super::{Row, TimelineFilters, TimelineMode, TimelineView, focus_query, progress_ratio};
use askama::Template;

struct WatchedPatchView<'a> {
    id: i64,
    custom: bool,
    watched: i64,
    total: i64,
    progress: u64,
    query: &'a str,
    unwatched: bool,
    mode: TimelineMode,
    focus: Option<i64>,
    up_next_id: Option<i64>,
    focused: Option<Row>,
    default_focused: Option<Row>,
    edit: PatchEdit<Row, Run>,
    other_up_next: Option<Row>,
    focus_picks: Vec<Row>,
}

impl WatchedPatchView<'_> {
    fn watched_label(&self) -> String {
        format_count(self.watched)
    }
    fn total_label(&self) -> String {
        format_count(self.total)
    }
    fn complete(&self) -> bool {
        self.total > 0 && self.watched == self.total
    }
    fn progress_ratio(&self) -> String {
        progress_ratio(self.progress)
    }
    fn is_reel(&self) -> bool {
        self.mode.is_reel()
    }
    fn focused_row(&self) -> Option<&Row> {
        self.focused.as_ref().or(self.default_focused.as_ref())
    }
    fn default_focused_row(&self) -> Option<&Row> {
        self.default_focused.as_ref()
    }
    fn up_next_row(&self) -> Option<&Row> {
        self.default_focused
            .as_ref()
            .filter(|row| Some(row.id) == self.up_next_id)
    }
    fn focused_id(&self) -> Option<i64> {
        self.focused_row().map(|row| row.id)
    }
    fn focus_query(&self) -> String {
        focus_query(self.focus)
    }
}

crate::http::tpl!(WatchedPatchTemplate<'a>, "timeline-watched-patch.html", view: &'a WatchedPatchView<'a>);
crate::http::tpl!(FullReloadFragment<'a>, "timeline-watched-full-reload.html", view: &'a TimelineView, message: &'a str);

impl TimelineView {
    pub(crate) fn render_watched_patch(
        snapshot: &SurgicalWatchedSnapshot,
        filters: &TimelineFilters,
    ) -> Result<String, askama::Error> {
        let custom = snapshot.custom_order;
        let to_row = |item: &super::super::WatchlistItem| Row::from_item(item, custom, false);
        let to_run = |items: &WatchedRunItems| {
            Run::Watched(WatchedRun {
                first_id: items.first_id,
                item_ids: items.item_ids.clone(),
                span: None,
                rows: items
                    .eager_items
                    .as_ref()
                    .map(|list| list.iter().map(to_row).collect()),
            })
        };
        let view = WatchedPatchView {
            id: snapshot.watchlist_id,
            custom,
            watched: snapshot.watched_items,
            total: snapshot.total_items,
            progress: snapshot.progress,
            query: &filters.query,
            unwatched: filters.unwatched,
            mode: filters.mode,
            focus: snapshot.focus_param,
            up_next_id: snapshot.new_up_next_id,
            focused: snapshot.focused_item.as_ref().map(to_row),
            default_focused: snapshot.default_focused_item.as_ref().map(to_row),
            edit: snapshot.edit.map_ref(to_row, to_run),
            other_up_next: snapshot.other_up_next.as_ref().map(to_row),
            focus_picks: snapshot.focus_pick_items.iter().map(to_row).collect(),
        };
        WatchedPatchTemplate { view: &view }.render()
    }

    pub(crate) fn render_watched_full_reload(
        &self,
        message: &str,
    ) -> Result<String, askama::Error> {
        FullReloadFragment {
            view: self,
            message,
        }
        .render()
    }
}
