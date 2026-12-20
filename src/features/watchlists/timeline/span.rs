use super::super::WatchlistItem;
use super::super::format::{display_year, display_year_str};
use super::Row;
use super::runs::{
    ABOVE_THE_FOLD_ROWS, ReleaseSection, Run, RunKind, TimelineSections, WatchedRun,
    WatchedRunBody, YearGroup, build_inline_run, build_row, group_items,
};

pub(super) const COLLAPSE_FOOTER_MIN_ITEMS: usize = 4;

#[derive(Debug)]
pub(super) struct WatchedSubGroup {
    pub(super) year: String,
    pub(super) continues_below: bool,
    pub(super) rows: Vec<Row>,
}

#[derive(Debug)]
pub(super) struct WatchedSpanMeta {
    pub(super) range_label: String,
    pub(super) year_count: usize,
    pub(super) bookends: String,
}

pub(super) fn item_year(item: &WatchlistItem) -> String {
    display_year(item.release_date.as_deref().unwrap_or(""))
}

pub(super) fn item_year_str(item: &WatchlistItem) -> &str {
    display_year_str(item.release_date.as_deref().unwrap_or(""))
}

pub(super) fn is_standalone_span(
    first_year: &str,
    last_year: &str,
    prev_year: Option<&str>,
    next_year: Option<&str>,
) -> bool {
    first_year != last_year || (prev_year != Some(first_year) && next_year != Some(last_year))
}

pub(super) fn span_metadata(items: &[&WatchlistItem]) -> WatchedSpanMeta {
    let first_year = items.first().map_or("", |item| item_year_str(item));
    let last_year = items.last().map_or("", |item| item_year_str(item));
    let range_label = if first_year == last_year {
        first_year.to_owned()
    } else {
        format!("{first_year}\u{2013}{last_year}")
    };
    let mut seen_years: Vec<&str> = Vec::new();
    for item in items {
        let year = item_year_str(item);
        if !seen_years.contains(&year) {
            seen_years.push(year);
        }
    }
    let first_title = items.first().map_or("", |item| item.title.as_str()).trim();
    let last_title = items.last().map_or("", |item| item.title.as_str()).trim();
    let bookends = if items.len() <= 1 || last_title.is_empty() || first_title == last_title {
        first_title.to_owned()
    } else if first_title.is_empty() {
        last_title.to_owned()
    } else {
        format!("{first_title} \u{2192} {last_title}")
    };
    WatchedSpanMeta {
        range_label,
        year_count: seen_years.len(),
        bookends,
    }
}

pub(super) fn build_watched_sub_groups(
    items: &[&WatchlistItem],
    continues_below: bool,
    group_deferred: bool,
    rendered_rows: &mut usize,
) -> Vec<WatchedSubGroup> {
    let mut sub_groups: Vec<WatchedSubGroup> = Vec::new();
    for item in items {
        let year = item_year(item);
        let deferred = !group_deferred && *rendered_rows >= ABOVE_THE_FOLD_ROWS;
        *rendered_rows += 1;
        let row = Row::from_item(item, false, deferred);
        if let Some(last) = sub_groups.last_mut().filter(|group| group.year == year) {
            last.rows.push(row);
        } else {
            sub_groups.push(WatchedSubGroup {
                year,
                continues_below: false,
                rows: vec![row],
            });
        }
    }
    if continues_below && let Some(last) = sub_groups.last_mut() {
        last.continues_below = true;
    }
    sub_groups
}

/// Reports whether the previous chunk ended inside a `YearGroup` matching `next_year`.
pub(crate) fn previous_chunk_ends_in_year<T>(
    previous: &[T],
    next_year: &str,
    unwatched: bool,
    is_watched: impl Fn(&T) -> bool,
    year_of: impl Fn(&T) -> &str,
) -> bool {
    let Some(last) = previous.last() else {
        return false;
    };
    if year_of(last) != next_year {
        return false;
    }
    if !unwatched || !is_watched(last) {
        return true;
    }
    let mut run_start = previous.len() - 1;
    while run_start > 0 && is_watched(&previous[run_start - 1]) {
        if year_of(&previous[run_start - 1]) != next_year {
            return false;
        }
        run_start -= 1;
    }
    run_start > 0 && year_of(&previous[run_start - 1]) == next_year
}

pub(super) fn build_sections(
    items: &[&WatchlistItem],
    custom: bool,
    unwatched: bool,
    expanded_item_ids: &[i64],
) -> TimelineSections {
    let mut rendered_rows = 0;
    if custom {
        let runs = group_items(items, false)
            .into_iter()
            .map(|group| {
                build_inline_run(
                    &group.items,
                    group.watched,
                    true,
                    unwatched,
                    expanded_item_ids,
                    false,
                    &mut rendered_rows,
                )
                .0
            })
            .collect();
        return TimelineSections::Custom(runs);
    }
    if !unwatched {
        return TimelineSections::Release(build_all_release_sections(items, &mut rendered_rows));
    }
    let groups = group_items(items, true);
    let mut sections: Vec<ReleaseSection> = Vec::new();
    for (index, group) in groups.iter().enumerate() {
        if group.watched {
            let first_year = group.items.first().map_or("", |item| item_year_str(item));
            let last_year = group.items.last().map_or("", |item| item_year_str(item));
            let prev_year = index
                .checked_sub(1)
                .and_then(|previous| groups[previous].items.last())
                .map(|item| item_year_str(item));
            let next_year = groups
                .get(index + 1)
                .and_then(|next| next.items.first())
                .map(|item| item_year_str(item));
            if is_standalone_span(first_year, last_year, prev_year, next_year) {
                let continues_below = next_year == Some(last_year);
                sections.push(ReleaseSection::WatchedSpan(build_span_run(
                    &group.items,
                    continues_below,
                    expanded_item_ids,
                    &mut rendered_rows,
                )));
                continue;
            }
        }
        push_into_year_group(
            &mut sections,
            &group.year,
            &group.items,
            group.watched,
            expanded_item_ids,
            &mut rendered_rows,
        );
    }
    TimelineSections::Release(sections)
}

fn build_all_release_sections(
    items: &[&WatchlistItem],
    rendered_rows: &mut usize,
) -> Vec<ReleaseSection> {
    let mut sections: Vec<ReleaseSection> = Vec::new();
    let mut iter = items.iter().copied().peekable();
    while let Some(first) = iter.next() {
        let year = item_year(first);
        let deferred = *rendered_rows >= ABOVE_THE_FOLD_ROWS;
        *rendered_rows += 1;
        let mut rows = vec![build_row(first, false, deferred, rendered_rows)];
        while let Some(next) = iter.next_if(|item| item_year_str(item) == year) {
            rows.push(build_row(next, false, deferred, rendered_rows));
        }
        let estimated_rows = rows.len() + 1;
        sections.push(ReleaseSection::Year(YearGroup {
            year,
            runs: vec![Run {
                kind: RunKind::Visible(rows),
            }],
            deferred,
            estimated_rows,
        }));
    }
    sections
}

fn push_into_year_group(
    sections: &mut Vec<ReleaseSection>,
    year: &str,
    items: &[&WatchlistItem],
    watched: bool,
    expanded_item_ids: &[i64],
    rendered_rows: &mut usize,
) {
    let needs_new_year = !matches!(
        sections.last(),
        Some(ReleaseSection::Year(previous)) if previous.year == year
    );
    if needs_new_year {
        let deferred = *rendered_rows >= ABOVE_THE_FOLD_ROWS;
        *rendered_rows += 1;
        sections.push(ReleaseSection::Year(YearGroup {
            year: year.to_owned(),
            runs: Vec::new(),
            deferred,
            estimated_rows: 1,
        }));
    }
    if let Some(ReleaseSection::Year(current)) = sections.last_mut() {
        let (run, estimated) = build_inline_run(
            items,
            watched,
            false,
            true,
            expanded_item_ids,
            current.deferred,
            rendered_rows,
        );
        current.estimated_rows += estimated;
        current.runs.push(run);
    }
}

fn build_span_run(
    items: &[&WatchlistItem],
    continues_below: bool,
    expanded_item_ids: &[i64],
    rendered_rows: &mut usize,
) -> Run {
    let item_ids: Vec<i64> = items.iter().map(|item| item.id).collect();
    let first_id = item_ids.first().copied().unwrap_or(0);
    let eager = item_ids.iter().any(|id| expanded_item_ids.contains(id));
    let body = if eager {
        WatchedRunBody::YearGroups(build_watched_sub_groups(
            items,
            continues_below,
            false,
            rendered_rows,
        ))
    } else {
        *rendered_rows += 1;
        WatchedRunBody::Lazy
    };
    Run {
        kind: RunKind::Watched(WatchedRun {
            first_id,
            item_ids,
            span: Some(Box::new(span_metadata(items))),
            body,
        }),
    }
}
