use super::super::ItemOrderMode;
use super::super::dialog::WatchlistForm;
use super::super::format::display_year_str;
use super::super::timeline_load::TimelineChunkSlice;
use super::runs::{self, ReleaseSection};
use super::{Row, TimelineFilters, TimelineView, WatchlistItem, span};
use askama::Template;

pub(crate) const CHUNK_SIZE: usize = 64;

pub(super) struct Window<'a> {
    pub(super) items: &'a [&'a WatchlistItem],
    pub(super) next_after: Option<i64>,
    pub(super) continues_year: bool,
}

/// Shared chunk-window calculation used by both in-memory `TimelineView` and DB `ItemStub` slicing.
/// Returns `(start_index, end_index, next_after, continues_year)`.
pub(crate) fn slice_window<T>(
    items: &[T],
    unwatched: bool,
    eager_ids: &[i64],
    after: Option<i64>,
    id_of: impl Fn(&T) -> i64,
    is_watched: impl Fn(&T) -> bool,
    year_of: impl Fn(&T) -> &str,
) -> (usize, usize, Option<i64>, bool) {
    let start = after.map_or(0, |id| {
        items
            .iter()
            .position(|item| id_of(item) == id)
            .map_or(items.len(), |index| index + 1)
    });
    let remaining = &items[start..];
    let continues_year = start > 0
        && remaining.first().is_some_and(|first| {
            span::previous_chunk_ends_in_year_group(
                &items[..start],
                year_of(first),
                unwatched,
                &is_watched,
                &year_of,
            )
        });
    let minimum = remaining
        .iter()
        .rposition(|item| eager_ids.contains(&id_of(item)))
        .map_or(0, |index| index + 1);
    let page_limit = if after.is_some() {
        CHUNK_SIZE
    } else {
        super::INITIAL_ROWS
    };
    let boundary = remaining
        .iter()
        .enumerate()
        .filter(|(_, item)| !unwatched || !is_watched(item))
        .skip(page_limit)
        .find(|(index, _)| *index >= minimum);
    let count = boundary.map_or(remaining.len(), |(index, _)| index);
    (
        start,
        start + count,
        boundary.map(|_| id_of(&remaining[count - 1])),
        continues_year,
    )
}

pub(super) fn window<'a>(
    items: &'a [&'a WatchlistItem],
    unwatched: bool,
    eager_ids: &[i64],
    after: Option<i64>,
) -> Window<'a> {
    let (start, end, next_after, continues_year) = slice_window(
        items,
        unwatched,
        eager_ids,
        after,
        |item| item.id,
        |item| item.is_watched,
        |item| year(item),
    );
    Window {
        items: &items[start..end],
        next_after,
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
            default_focus: slice
                .default_focused
                .as_ref()
                .map(|item| Row::from_item(item, custom, false)),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::watchlists::MediaType;
    use proptest::prelude::*;

    fn make_item(id: i64, is_watched: bool, release_date: Option<String>) -> WatchlistItem {
        WatchlistItem {
            id,
            watchlist_id: 1,
            tmdb_id: format!("id-{id}"),
            source: "tmdb".into(),
            media_type: MediaType::Movie,
            title: format!("Item {id}"),
            parent_id: None,
            parent_title: None,
            season: None,
            episode: None,
            poster_path: None,
            release_date,
            vote_average: None,
            runtime: None,
            custom_rank: Some(id),
            is_watched,
            authors: None,
            added_at: "2024-01-01 00:00:00".into(),
        }
    }

    fn item_list_strategy() -> impl Strategy<Value = Vec<WatchlistItem>> {
        let dates = prop_oneof![
            Just(None),
            Just(Some("2020-01-01".to_owned())),
            Just(Some("2021-06-01".to_owned())),
            Just(Some("2022-12-01".to_owned())),
        ];
        prop::collection::vec((any::<bool>(), dates), 0..160).prop_map(|specs| {
            specs
                .into_iter()
                .enumerate()
                .map(|(index, (watched, date))| {
                    make_item(i64::try_from(index + 1).unwrap(), watched, date)
                })
                .collect()
        })
    }

    proptest! {
        #[test]
        fn walking_chunks_partitions_every_item_and_breaks_only_before_unwatched_rows(
            items in item_list_strategy(),
            unwatched in any::<bool>(),
            eager_index in prop::option::of(0_usize..160),
        ) {
            let refs: Vec<&WatchlistItem> = items.iter().collect();
            let eager_ids: Vec<i64> = eager_index
                .and_then(|index| items.get(index % items.len().max(1)))
                .map(|item| vec![item.id])
                .unwrap_or_default();
            let (mut collected, mut after, mut first_chunk) = (Vec::new(), None, true);
            loop {
                let slice = window(&refs, unwatched, &eager_ids, after);
                if first_chunk {
                    prop_assert!(!slice.continues_year);
                    for eager_id in &eager_ids {
                        prop_assert!(slice.items.iter().any(|item| item.id == *eager_id));
                    }
                    first_chunk = false;
                } else if let Some(first) = slice.items.first() {
                    let prev_pos = items.iter().position(|item| item.id == after.unwrap()).unwrap();
                    prop_assert_eq!(
                        slice.continues_year,
                        span::previous_chunk_ends_in_year_group(&items[..=prev_pos], year(first), unwatched, |item| item.is_watched, year)
                    );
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
