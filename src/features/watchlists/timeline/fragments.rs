use super::super::dialog::WatchlistForm;
use super::super::format::{display_year_str, format_count};
use super::super::snapshot::{TimelineChunkSlice, WatchedRunSlice};
use super::super::{
    FocusSnapshot, ItemOrderMode, PatchEdit, SurgicalWatchedSnapshot, WatchedRunItems, WatchlistDetail, WatchlistItem,
};
use super::runs::{
    self, ABOVE_THE_FOLD_ROWS, GroupingMode, ReleaseSection, Run, WatchedRun, WatchedSpan, group_items, item_year_str,
    previous_chunk_ends_in_year_group,
};
use super::{Row, TimelineFilters, TimelineMode, TimelineView, focus_query, progress_ratio};
use askama::Template;

pub(crate) const CHUNK_SIZE: usize = 64;

pub(super) struct Window<'a> {
    pub(super) items: &'a [&'a WatchlistItem],
    pub(super) next_after: Option<i64>,
    pub(super) continues_year: bool,
}

pub(crate) fn slice_window<T>(
    items: &[T],
    unwatched: bool,
    eager_ids: &[i64],
    after: Option<i64>,
    id_of: impl Fn(&T) -> i64,
    is_watched: impl Fn(&T) -> bool,
    year_of: impl Fn(&T) -> &str,
) -> (usize, usize, Option<i64>, bool) {
    let start =
        after.map_or(0, |id| items.iter().position(|item| id_of(item) == id).map_or(items.len(), |index| index + 1));
    let remaining = &items[start..];
    let continues_year = start > 0
        && remaining.first().is_some_and(|first| {
            previous_chunk_ends_in_year_group(&items[..start], year_of(first), unwatched, &is_watched, &year_of)
        });
    let minimum = remaining.iter().rposition(|item| eager_ids.contains(&id_of(item))).map_or(0, |index| index + 1);
    let page_limit = if after.is_some() { CHUNK_SIZE } else { super::INITIAL_ROWS };
    let boundary = remaining
        .iter()
        .enumerate()
        .filter(|(_, item)| !unwatched || !is_watched(item))
        .skip(page_limit)
        .find(|(index, _)| *index >= minimum);
    let count = boundary.map_or(remaining.len(), |(index, _)| index);
    (start, start + count, boundary.map(|_| id_of(&remaining[count - 1])), continues_year)
}

pub(super) fn window<'a>(
    items: &'a [&'a WatchlistItem],
    unwatched: bool,
    eager_ids: &[i64],
    after: Option<i64>,
) -> Window<'a> {
    let (start, end, next_after, continues_year) =
        slice_window(items, unwatched, eager_ids, after, |item| item.id, |item| item.is_watched, |item| year(item));
    Window { items: &items[start..end], next_after, continues_year }
}
fn year(item: &WatchlistItem) -> &str {
    display_year_str(item.release_date.as_deref().unwrap_or_default())
}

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
        focus_query(self.focus)
    }
    fn focus_rows(&self, _previous_focus: &Option<i64>) -> impl Iterator<Item = &Row> {
        self.pick_rows.iter()
    }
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
        self.default_focused.as_ref().filter(|row| Some(row.id) == self.up_next_id)
    }
    fn focused_id(&self) -> Option<i64> {
        self.focused_row().map(|row| row.id)
    }
    fn focus_query(&self) -> String {
        focus_query(self.focus)
    }
}

crate::http::tpl!(Chunk<'a>, "timeline-chunk.html", view: &'a TimelineView);
crate::http::tpl!(FocusFragment<'a>, "watchlist-focus-fragment.html", view: &'a FocusView<'a>, previous_focus: Option<i64>);
crate::http::tpl!(WatchedRunTemplate<'a>, "timeline-watched-run.html", view: WatchedRunView<'a>);
crate::http::tpl!(WatchedPatchTemplate<'a>, "timeline-watched-patch.html", view: &'a WatchedPatchView<'a>);
crate::http::tpl!(FullReloadFragment<'a>, "timeline-watched-full-reload.html", view: &'a TimelineView, message: &'a str);

impl TimelineView {
    pub(crate) fn render_chunk_slice(
        slice: &TimelineChunkSlice,
        filters: &TimelineFilters,
    ) -> Result<Option<String>, askama::Error> {
        let list = &slice.watchlist;
        let custom = list.item_order_mode == ItemOrderMode::Custom;
        let item_refs: Vec<&WatchlistItem> = slice.items.iter().collect();
        let focus = slice.focus_exists.then_some(filters.focus).flatten();
        let eager_ids: Vec<i64> = focus.into_iter().collect();
        let view = Self {
            id: list.id,
            name: list.name.clone(),
            description: String::new(),
            description_expandable: false,
            custom,
            progress: 0,
            watched: 0,
            total: 0,
            query: filters.query.clone(),
            unwatched: filters.unwatched,
            mode: filters.mode,
            default_focus: slice.default_focused.as_ref().map(|item| Row::from_item(item, custom, false)),
            next_after: slice.next_after,
            continues_year: slice.continues_year,
            sections: runs::build_sections(&item_refs, custom, filters.unwatched, &eager_ids),
            shared_episode_parent: None,
            focus,
            paused: list.paused_at.is_some(),
            form: WatchlistForm::edit(list),
        };
        if view.is_empty() {
            return Ok(None);
        }
        Chunk { view: &view }.render().map(Some)
    }

    pub(crate) fn render_focus_snapshot(
        snapshot: &FocusSnapshot,
        filters: &TimelineFilters,
        previous_focus: Option<i64>,
    ) -> Result<String, askama::Error> {
        let to_row = |item| Row::from_item(item, snapshot.custom_order, false);
        let focused = snapshot.requested.as_ref().map(to_row);
        let default_focused = snapshot.default_focused.as_ref().map(to_row);
        let previous = snapshot
            .previous
            .as_ref()
            .map(to_row)
            .or_else(|| previous_focus.is_none().then(|| default_focused.clone()).flatten());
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
        FocusFragment { view: &view, previous_focus }.render()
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
        let filtered: Vec<&WatchlistItem> =
            detail.items.iter().filter(|item| item.matches_text(&normalized_query)).collect();
        let groups = group_items(&filtered, GroupingMode::from_view(custom, true));
        let Some(index) =
            groups.iter().position(|group| group.watched && group.items.iter().any(|item| item.id == start_item_id))
        else {
            return Ok(None);
        };
        let prev_year =
            index.checked_sub(1).and_then(|previous| groups[previous].items.last()).map(|item| item_year_str(item));
        let next_year = groups.get(index + 1).and_then(|next| next.items.first()).map(|item| item_year_str(item));
        render_watched_run_items(list.id, custom, &groups[index].items, prev_year, next_year, query, mode)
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

    pub(crate) fn render_watched_patch(
        snapshot: &SurgicalWatchedSnapshot,
        filters: &TimelineFilters,
    ) -> Result<String, askama::Error> {
        let custom = snapshot.custom_order;
        let to_row = |item: &WatchlistItem| Row::from_item(item, custom, false);
        let to_run = |items: &WatchedRunItems| {
            Run::Watched(WatchedRun {
                first_id: items.first_id,
                item_ids: items.item_ids.clone(),
                span: None,
                rows: items.eager_items.as_ref().map(|list| list.iter().map(to_row).collect()),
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

    pub(crate) fn render_watched_full_reload(&self, message: &str) -> Result<String, askama::Error> {
        FullReloadFragment { view: self, message }.render()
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
    let span = (!custom).then(|| WatchedSpan::try_standalone(items, prev_year, next_year)).flatten();
    let rows = items
        .iter()
        .enumerate()
        .map(|(index, item)| Row::from_item(item, custom, index >= ABOVE_THE_FOLD_ROWS))
        .collect();
    WatchedRunTemplate { view: WatchedRunView { id, custom, query, unwatched: true, mode, span, rows } }
        .render()
        .map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::watchlists::test_item;
    use proptest::prelude::*;

    fn item_list_strategy() -> impl Strategy<Value = Vec<WatchlistItem>> {
        let dates = prop_oneof![
            Just(None),
            Just(Some("2020-01-01".to_owned())),
            Just(Some("2021-06-01".to_owned())),
            Just(Some("2022-12-01".to_owned()))
        ];
        prop::collection::vec((any::<bool>(), dates), 0..160).prop_map(|specs| {
            specs
                .into_iter()
                .enumerate()
                .map(|(index, (watched, date))| test_item(i64::try_from(index + 1).unwrap(), watched, date))
                .collect()
        })
    }
    proptest! {
        #[test]
        fn walking_chunks_partitions_every_item_and_breaks_only_before_unwatched_rows(
            items in item_list_strategy(), unwatched in any::<bool>(), eager_index in prop::option::of(0_usize..160),
        ) {
            let refs: Vec<&WatchlistItem> = items.iter().collect();
            let eager_ids: Vec<i64> = eager_index.and_then(|index| items.get(index % items.len().max(1))).map(|item| vec![item.id]).unwrap_or_default();
            let (mut collected, mut after, mut first_chunk) = (Vec::new(), None, true);
            loop {
                let slice = window(&refs, unwatched, &eager_ids, after);
                if first_chunk {
                    prop_assert!(!slice.continues_year);
                    for eager_id in &eager_ids { prop_assert!(slice.items.iter().any(|item| item.id == *eager_id)); }
                    first_chunk = false;
                } else if let Some(first) = slice.items.first() {
                    let prev_pos = items.iter().position(|item| item.id == after.unwrap()).unwrap();
                    prop_assert_eq!(slice.continues_year, previous_chunk_ends_in_year_group(&items[..=prev_pos], year(first), unwatched, |item| item.is_watched, year));
                }
                collected.extend(slice.items.iter().map(|item| item.id));
                match slice.next_after {
                    Some(last_id) => {
                        prop_assert_eq!(slice.items.last().map(|item| item.id), Some(last_id));
                        let next_pos = items.iter().position(|item| item.id == last_id).unwrap() + 1;
                        if unwatched { prop_assert!(!items[next_pos].is_watched); }
                        after = Some(last_id);
                    }
                    None => break,
                }
            }
            prop_assert_eq!(collected, items.iter().map(|item| item.id).collect::<Vec<_>>());
        }
    }
}
