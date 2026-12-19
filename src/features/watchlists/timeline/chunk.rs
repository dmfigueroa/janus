use super::super::ItemOrderMode;
use super::super::dialog::WatchlistForm;
use super::super::format::display_year_str;
use super::super::timeline_load::TimelineChunkSlice;
use super::{Row, TimelineFilters, TimelineView, WatchlistItem, runs};
use askama::Template;

pub(crate) const CHUNK_SIZE: usize = 64;

pub(super) struct Window<'a> {
    pub(super) items: &'a [&'a WatchlistItem],
    pub(super) next_after: Option<i64>,
    pub(super) continues_year: bool,
}

pub(super) fn window<'a>(
    items: &'a [&'a WatchlistItem],
    unwatched: bool,
    eager_ids: &[i64],
    after: Option<i64>,
) -> Window<'a> {
    let start = after.map_or(0, |id| {
        items
            .iter()
            .position(|item| item.id == id)
            .map_or(items.len(), |index| index + 1)
    });
    let remaining = &items[start..];
    let continues_year = start > 0
        && remaining
            .first()
            .is_some_and(|first| year(first) == year(items[start - 1]));
    let minimum = remaining
        .iter()
        .rposition(|item| eager_ids.contains(&item.id))
        .map_or(0, |index| index + 1);
    // Keep the next row unwatched so a toggle at the boundary cannot merge into an unloaded run.
    let boundary = remaining
        .iter()
        .enumerate()
        .filter(|(_, item)| !unwatched || !item.is_watched)
        .skip(if after.is_some() {
            CHUNK_SIZE
        } else {
            super::INITIAL_ROWS
        })
        .find(|(index, _)| *index >= minimum);
    let count = boundary.map_or(remaining.len(), |(index, _)| index);
    Window {
        items: &remaining[..count],
        next_after: boundary.map(|_| remaining[count - 1].id),
        continues_year,
    }
}

fn year(item: &WatchlistItem) -> &str {
    display_year_str(item.release_date.as_deref().unwrap_or_default())
}

#[derive(Template)]
#[template(path = "timeline-chunk.html")]
struct Chunk<'a> {
    view: &'a TimelineView,
}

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
        let default_focus = slice
            .default_focused
            .as_ref()
            .map(|item| Row::from_item(item, custom, false));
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
            default_focus,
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
}
