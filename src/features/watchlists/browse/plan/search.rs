use super::super::super::discovery::folded;
use super::super::super::format::format_count;
use super::super::{BrowseError, BrowseMode, encode};
use super::{BrowseRow, PlannedBrowse, PlannedSection, page_ids, totals_text};

struct SearchCursorOffset(usize);

pub(super) fn plan(
    rows: &[BrowseRow<'_>],
    query: String,
    cursor: String,
    offset: usize,
    search: String,
) -> Result<PlannedBrowse, BrowseError> {
    let mut ordered = rows
        .iter()
        .filter(|row| folded(&row.record.name).contains(&search))
        .collect::<Vec<_>>();
    ordered.sort_by(|left, right| left.record.compare_recency(right.record));
    let total_matches = ordered.len();
    let (card_ids, next_offset) = page_search(&ordered, SearchCursorOffset(offset));
    let search = Some(search);
    let next_cursor = next_offset.map(|next| encode(next, &search)).transpose()?;
    let sections = (!card_ids.is_empty())
        .then_some(PlannedSection::Loaded {
            title: None,
            create_tile: true,
            card_count: total_matches,
        })
        .into_iter()
        .collect();
    let summary = summary_line(&query, total_matches, rows.len());
    let totals = totals_line(rows);
    Ok(PlannedBrowse {
        card_ids,
        query,
        cursor,
        heading: "Search results",
        summary,
        totals,
        sections,
        next_cursor,
        empty_message: (total_matches == 0).then_some("No watchlists match your search."),
        mode: BrowseMode::Search,
    })
}

fn page_search(
    matches: &[&BrowseRow<'_>],
    offset: SearchCursorOffset,
) -> (Vec<i64>, Option<usize>) {
    page_ids(matches, offset.0)
}

fn summary_line(query: &str, matches: usize, total: usize) -> String {
    if query.is_empty() {
        return String::new();
    }
    format!(
        "{} of {} watchlist{}",
        format_count(matches),
        format_count(total),
        if total == 1 { "" } else { "s" }
    )
}

fn totals_line(rows: &[BrowseRow<'_>]) -> String {
    totals_text(
        rows.len(),
        rows.iter().map(|row| row.total_items).sum::<i64>(),
    )
}
