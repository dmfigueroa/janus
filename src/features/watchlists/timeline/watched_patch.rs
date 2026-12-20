use super::super::format::format_count;
use super::super::{SurgicalWatchedSnapshot, TimelineEdit, WatchedRunItems};
use super::runs::{ReleaseSection, Run, RunKind, WatchedRun, WatchedRunBody};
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
            focused: snapshot
                .focused_item
                .as_ref()
                .map(|item| Row::from_item(item, custom, false)),
            default_focused: snapshot
                .default_focused_item
                .as_ref()
                .map(|item| Row::from_item(item, custom, false)),
            edit: build_patch_edit(&snapshot.edit, custom),
            other_up_next: snapshot
                .other_up_next
                .as_ref()
                .map(|item| Row::from_item(item, custom, false)),
            focus_picks: snapshot
                .focus_pick_items
                .iter()
                .map(|item| Row::from_item(item, custom, false))
                .collect(),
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
    match edit {
        TimelineEdit::None => PatchEdit::None,
        TimelineEdit::ReplaceRow(item) => {
            PatchEdit::ReplaceRow(Row::from_item(item, custom, false))
        }
        TimelineEdit::CollapseItemIntoRun { item_id, run } => PatchEdit::CollapseItemIntoRun {
            item_id: *item_id,
            run: build_run(run.first_id, run, custom),
        },
        TimelineEdit::MergeIntoPreviousRun {
            prev_first_id,
            item_id,
            run,
        } => PatchEdit::MergeIntoPreviousRun {
            item_id: *item_id,
            run: build_run(*prev_first_id, run, custom),
        },
        TimelineEdit::MergeIntoNextRun {
            item_id,
            next_first_id,
            run,
        } => PatchEdit::MergeIntoNextRun {
            item_id: *item_id,
            next_first_id: *next_first_id,
            run: build_run(run.first_id, run, custom),
        },
        TimelineEdit::BridgeRuns {
            prev_first_id,
            item_id,
            next_first_id,
            run,
        } => PatchEdit::BridgeRuns {
            item_id: *item_id,
            next_first_id: *next_first_id,
            run: build_run(*prev_first_id, run, custom),
        },
        TimelineEdit::SplitRun {
            old_first_id,
            left,
            item,
            right,
        } => PatchEdit::SplitRun {
            old_first_id: *old_first_id,
            left: left
                .as_ref()
                .map(|run| build_run(run.first_id, run, custom)),
            item: Box::new(Row::from_item(item, custom, false)),
            right: right
                .as_ref()
                .map(|run| build_run(run.first_id, run, custom)),
        },
    }
}

fn build_run(first_id: i64, run: &WatchedRunItems, custom: bool) -> Run {
    let body = match run.eager_items.as_ref() {
        Some(items) => WatchedRunBody::Rows(
            items
                .iter()
                .map(|item| Row::from_item(item, custom, false))
                .collect(),
        ),
        None => WatchedRunBody::Lazy,
    };
    Run {
        kind: RunKind::Watched(WatchedRun {
            first_id,
            item_ids: run.item_ids.clone(),
            span: None,
            body,
        }),
    }
}
