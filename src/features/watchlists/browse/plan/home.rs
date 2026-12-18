use super::super::super::WatchlistLifecycle;
use super::super::{BrowseError, BrowseMode, encode};
use super::{BrowseRow, PlannedBrowse, PlannedSection, page_ids, totals_text};

struct HomeCensus {
    rotation: usize,
    completed: usize,
    empty: usize,
    paused: usize,
    watchlists: usize,
    items: i64,
}

struct RotationCursorOffset(usize);

pub(super) fn plan(
    rows: &[BrowseRow<'_>],
    cursor: String,
    offset: usize,
) -> Result<PlannedBrowse, BrowseError> {
    let mut rotation = Vec::new();
    let mut completed = 0;
    let mut empty = 0;
    let mut paused = 0;
    let mut items = 0_i64;
    for row in rows {
        items += row.total_items;
        match row.lifecycle() {
            WatchlistLifecycle::Rotation => rotation.push(row),
            WatchlistLifecycle::Completed => completed += 1,
            WatchlistLifecycle::Empty => empty += 1,
            WatchlistLifecycle::Paused => paused += 1,
        }
    }
    rotation.sort_by(|left, right| left.record.compare_recency(right.record));
    let (card_ids, next_offset) = page_rotation(&rotation, RotationCursorOffset(offset));
    let next_cursor = next_offset.map(|next| encode(next, &None)).transpose()?;
    Ok(home_page(
        HomeCensus {
            rotation: rotation.len(),
            completed,
            empty,
            paused,
            watchlists: rows.len(),
            items,
        },
        card_ids,
        cursor,
        next_cursor,
    ))
}

fn home_page(
    census: HomeCensus,
    card_ids: Vec<i64>,
    cursor: String,
    next_cursor: Option<String>,
) -> PlannedBrowse {
    PlannedBrowse {
        card_ids,
        query: String::new(),
        cursor,
        heading: "Watchlists",
        summary: String::new(),
        totals: totals_text(census.watchlists, census.items),
        sections: home_sections(&census),
        next_cursor,
        empty_message: (census.watchlists == 0).then_some("No watchlists yet."),
        mode: BrowseMode::Home,
    }
}

fn home_sections(census: &HomeCensus) -> Vec<PlannedSection> {
    let mut sections = vec![PlannedSection::Loaded {
        title: Some("Watchlists"),
        create_tile: true,
        card_count: census.rotation,
    }];
    for (title, key, count) in [
        ("Completed", WatchlistLifecycle::COMPLETED, census.completed),
        ("Empty", WatchlistLifecycle::EMPTY, census.empty),
        ("Paused", WatchlistLifecycle::PAUSED, census.paused),
    ] {
        if count > 0 {
            sections.push(PlannedSection::Deferred {
                title,
                key,
                card_count: count,
            });
        }
    }
    sections
}

fn page_rotation(
    rotation: &[&BrowseRow<'_>],
    offset: RotationCursorOffset,
) -> (Vec<i64>, Option<usize>) {
    page_ids(rotation, offset.0)
}
