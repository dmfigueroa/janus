use super::super::WatchlistItem;
use super::super::format::display_year_str;

#[derive(Clone, Copy, Debug)]
pub(super) enum GroupingMode {
    CustomAll,
    CustomFoldWatched,
    ReleaseAll,
    ReleaseFoldWatched,
}

impl GroupingMode {
    pub(super) fn from_view(custom: bool, unwatched: bool) -> Self {
        match (custom, unwatched) {
            (true, false) => Self::CustomAll,
            (true, true) => Self::CustomFoldWatched,
            (false, false) => Self::ReleaseAll,
            (false, true) => Self::ReleaseFoldWatched,
        }
    }

    pub(super) fn joins(
        self,
        first: &WatchlistItem,
        first_year: &str,
        next: &WatchlistItem,
    ) -> bool {
        match self {
            Self::CustomAll => true,
            Self::CustomFoldWatched => next.is_watched == first.is_watched,
            Self::ReleaseAll => item_year_str(next) == first_year,
            Self::ReleaseFoldWatched => {
                next.is_watched == first.is_watched
                    && (first.is_watched || item_year_str(next) == first_year)
            }
        }
    }
}

#[derive(Debug)]
pub(super) struct WatchedSpan {
    pub(super) range_label: String,
    pub(super) year_count: usize,
    pub(super) bookends: String,
    pub(super) continues_below: bool,
    pub(super) collapse_footer: bool,
}

impl WatchedSpan {
    pub(super) fn try_standalone(
        items: &[&WatchlistItem],
        prev_year: Option<&str>,
        next_year: Option<&str>,
    ) -> Option<Self> {
        let first_year = items.first().map_or("", |item| item_year_str(item));
        let last_year = items.last().map_or("", |item| item_year_str(item));
        let shares_single_year_with_neighbor = first_year == last_year
            && (prev_year == Some(first_year) || next_year == Some(last_year));
        if shares_single_year_with_neighbor {
            return None;
        }
        let range_label = if first_year == last_year {
            first_year.to_owned()
        } else {
            format!("{first_year}\u{2013}{last_year}")
        };
        let mut years = Vec::new();
        for item in items {
            let year = item_year_str(item);
            if !years.contains(&year) {
                years.push(year);
            }
        }
        let first_title = items.first().map_or("", |item| item.title.trim());
        let last_title = items.last().map_or("", |item| item.title.trim());
        let bookends = if items.len() <= 1 || last_title.is_empty() || first_title == last_title {
            first_title.to_owned()
        } else if first_title.is_empty() {
            last_title.to_owned()
        } else {
            format!("{first_title} \u{2192} {last_title}")
        };
        Some(Self {
            range_label,
            year_count: years.len(),
            bookends,
            continues_below: next_year == Some(last_year),
            collapse_footer: items.len() >= 4,
        })
    }
}

pub(super) fn item_year_str(item: &WatchlistItem) -> &str {
    display_year_str(item.release_date.as_deref().unwrap_or(""))
}

pub(crate) fn previous_chunk_ends_in_year_group<T>(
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
    trailing_watched_run_belongs_to_year_group(previous, next_year, is_watched, year_of)
}

fn trailing_watched_run_belongs_to_year_group<T>(
    previous: &[T],
    year: &str,
    is_watched: impl Fn(&T) -> bool,
    year_of: impl Fn(&T) -> &str,
) -> bool {
    let mut run_start = previous.len() - 1;
    while run_start > 0 && is_watched(&previous[run_start - 1]) {
        if year_of(&previous[run_start - 1]) != year {
            return false;
        }
        run_start -= 1;
    }
    run_start > 0 && year_of(&previous[run_start - 1]) == year
}
