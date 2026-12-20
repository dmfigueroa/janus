use super::super::format::format_count;
use super::super::{SurgicalWatchedSnapshot, TimelineEdit, WatchedRunItems};
use super::runs::{ReleaseSection, Run, WatchedRun};
use super::{Row, TimelineFilters, TimelineMode, TimelineView};
use askama::Template;

enum PatchEdit {
    None,
    ReplaceRow(Row),
    CollapseItemIntoRun {
        item_id: i64,
        run: Run,
    },
    MergeIntoPreviousRun {
        item_id: i64,
        run: Run,
    },
    MergeIntoNextRun {
        item_id: i64,
        next_first_id: i64,
        run: Run,
    },
    BridgeRuns {
        item_id: i64,
        next_first_id: i64,
        run: Run,
    },
    SplitRun {
        old_first_id: i64,
        left: Option<Run>,
        item: Box<Row>,
        right: Option<Run>,
    },
}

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
    edit: PatchEdit,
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
        let clamped = self.progress.min(100);
        format!("{}.{:02}", clamped / 100, clamped % 100)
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
        self.focus
            .map(|id| format!("&focus={id}"))
            .unwrap_or_default()
    }
}

#[derive(Template)]
#[template(path = "timeline-watched-patch.html")]
struct WatchedPatchTemplate<'a> {
    view: &'a WatchedPatchView<'a>,
}

#[derive(Template)]
#[template(path = "timeline-watched-full-reload.html")]
struct FullReloadFragment<'a> {
    view: &'a TimelineView,
    message: &'a str,
}

impl TimelineView {
    pub(crate) fn render_watched_patch(
        snapshot: &SurgicalWatchedSnapshot,
        filters: &TimelineFilters,
    ) -> Result<String, askama::Error> {
        let custom = snapshot.custom_order;
        let to_row = |item| Row::from_item(item, custom, false);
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
            edit: build_patch_edit(&snapshot.edit, custom),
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

fn build_patch_edit(edit: &TimelineEdit, custom: bool) -> PatchEdit {
    let run = |first_id: i64, items: &WatchedRunItems| {
        let rows = items.eager_items.as_ref().map(|list| {
            list.iter()
                .map(|item| Row::from_item(item, custom, false))
                .collect()
        });
        Run::Watched(WatchedRun {
            first_id,
            item_ids: items.item_ids.clone(),
            span: None,
            rows,
        })
    };
    match edit {
        TimelineEdit::None => PatchEdit::None,
        TimelineEdit::ReplaceRow(item) => {
            PatchEdit::ReplaceRow(Row::from_item(item, custom, false))
        }
        TimelineEdit::CollapseItemIntoRun { item_id, run: r } => PatchEdit::CollapseItemIntoRun {
            item_id: *item_id,
            run: run(r.first_id, r),
        },
        TimelineEdit::MergeIntoPreviousRun {
            prev_first_id,
            item_id,
            run: r,
        } => PatchEdit::MergeIntoPreviousRun {
            item_id: *item_id,
            run: run(*prev_first_id, r),
        },
        TimelineEdit::MergeIntoNextRun {
            item_id,
            next_first_id,
            run: r,
        } => PatchEdit::MergeIntoNextRun {
            item_id: *item_id,
            next_first_id: *next_first_id,
            run: run(r.first_id, r),
        },
        TimelineEdit::BridgeRuns {
            prev_first_id,
            item_id,
            next_first_id,
            run: r,
        } => PatchEdit::BridgeRuns {
            item_id: *item_id,
            next_first_id: *next_first_id,
            run: run(*prev_first_id, r),
        },
        TimelineEdit::SplitRun {
            old_first_id,
            left,
            item,
            right,
        } => PatchEdit::SplitRun {
            old_first_id: *old_first_id,
            left: left.as_ref().map(|r| run(r.first_id, r)),
            item: Box::new(Row::from_item(item, custom, false)),
            right: right.as_ref().map(|r| run(r.first_id, r)),
        },
    }
}
