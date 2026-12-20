use super::super::WatchlistItem;
use super::super::format::{display_year, display_year_str, format_count};
use super::Row;

pub(super) const ABOVE_THE_FOLD_ROWS: usize = 15;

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

    pub(super) fn joins(self, first: &WatchlistItem, first_year: &str, next: &WatchlistItem) -> bool {
        match self {
            Self::CustomAll => true,
            Self::CustomFoldWatched => next.is_watched == first.is_watched,
            Self::ReleaseAll => item_year_str(next) == first_year,
            Self::ReleaseFoldWatched => {
                next.is_watched == first.is_watched && (first.is_watched || item_year_str(next) == first_year)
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
        if first_year == last_year && (prev_year == Some(first_year) || next_year == Some(last_year)) {
            return None;
        }
        let range_label =
            if first_year == last_year { first_year.to_owned() } else { format!("{first_year}\u{2013}{last_year}") };
        let mut years = Vec::new();
        for year in items.iter().map(|item| item_year_str(item)) {
            if !years.contains(&year) {
                years.push(year);
            }
        }
        let first_title = items.first().map_or("", |item| item.title.trim());
        let last_title = items.last().map_or("", |item| item.title.trim());
        let bookends =
            match (items.len() <= 1 || first_title == last_title, first_title.is_empty(), last_title.is_empty()) {
                (true, _, _) | (_, false, true) => first_title.to_owned(),
                (_, true, _) => last_title.to_owned(),
                _ => format!("{first_title} \u{2192} {last_title}"),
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

pub(super) fn previous_chunk_ends_in_year_group<T>(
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

#[derive(Debug)]
pub(super) enum ReleaseSection {
    Year(YearGroup),
    WatchedSpan(Run),
}

#[derive(Debug)]
pub(super) struct YearGroup {
    pub(super) year: String,
    pub(super) runs: Vec<Run>,
    pub(super) deferred: bool,
    pub(super) estimated_rows: usize,
}

#[derive(Debug)]
pub(super) enum TimelineSections {
    Custom(Vec<Run>),
    Release(Vec<ReleaseSection>),
}

impl TimelineSections {
    pub(super) fn is_empty(&self) -> bool {
        match self {
            Self::Custom(runs) => runs.is_empty(),
            Self::Release(sections) => sections.is_empty(),
        }
    }

    pub(super) fn custom_runs(&self) -> &[Run] {
        match self {
            Self::Custom(runs) => runs,
            Self::Release(_) => &[],
        }
    }

    pub(super) fn release_sections(&self) -> &[ReleaseSection] {
        match self {
            Self::Custom(_) => &[],
            Self::Release(sections) => sections,
        }
    }

    pub(super) fn find_row(&self, predicate: impl Fn(&Row) -> bool) -> Option<&Row> {
        match self {
            Self::Custom(runs) => runs.iter().flat_map(Run::rows).find(|row| predicate(row)),
            Self::Release(sections) => sections
                .iter()
                .flat_map(|section| match section {
                    ReleaseSection::Year(group) => group.runs.as_slice(),
                    ReleaseSection::WatchedSpan(run) => std::slice::from_ref(run),
                })
                .flat_map(Run::rows)
                .find(|row| predicate(row)),
        }
    }
}

#[derive(Debug)]
pub(super) enum Run {
    Visible(Vec<Row>),
    Watched(WatchedRun),
}

#[derive(Debug)]
pub(super) struct WatchedRun {
    pub(super) first_id: i64,
    pub(super) item_ids: Vec<i64>,
    pub(super) span: Option<Box<WatchedSpan>>,
    pub(super) rows: Option<Vec<Row>>,
}

impl Run {
    pub(super) fn is_watched(&self) -> bool {
        matches!(self, Self::Watched(_))
    }

    pub(super) fn span(&self) -> Option<&WatchedSpan> {
        match self {
            Self::Watched(run) => run.span.as_deref(),
            Self::Visible(_) => None,
        }
    }

    pub(super) fn is_open(&self) -> bool {
        matches!(self, Self::Watched(WatchedRun { rows: Some(_), .. }))
    }

    pub(super) fn is_lazy(&self) -> bool {
        matches!(self, Self::Watched(WatchedRun { rows: None, .. }))
    }

    pub(super) fn first_id(&self) -> i64 {
        match self {
            Self::Watched(run) => run.first_id,
            Self::Visible(rows) => rows.first().map_or(0, |row| row.id),
        }
    }

    pub(super) fn item_count(&self) -> usize {
        match self {
            Self::Visible(rows) => rows.len(),
            Self::Watched(run) => run.item_ids.len(),
        }
    }

    pub(super) fn count_label(&self) -> String {
        format_count(self.item_count())
    }

    pub(super) fn item_ids_csv(&self) -> String {
        match self {
            Self::Watched(run) => run.item_ids.iter().map(i64::to_string).collect::<Vec<_>>().join(","),
            Self::Visible(_) => String::new(),
        }
    }

    pub(super) fn rows(&self) -> &[Row] {
        match self {
            Self::Visible(rows) => rows,
            Self::Watched(run) => run.rows.as_deref().unwrap_or(&[]),
        }
    }
}

pub(super) struct ItemGroup<'a> {
    pub(super) year: String,
    pub(super) watched: bool,
    pub(super) items: Vec<&'a WatchlistItem>,
}

pub(super) fn group_items<'a>(items: &[&'a WatchlistItem], mode: GroupingMode) -> Vec<ItemGroup<'a>> {
    let mut iter = items.iter().copied().peekable();
    let mut groups = Vec::new();
    while let Some(first) = iter.next() {
        let year = display_year(first.release_date.as_deref().unwrap_or(""));
        let mut chunk = vec![first];
        while let Some(next) = iter.next_if(|item| mode.joins(first, &year, item)) {
            chunk.push(next);
        }
        groups.push(ItemGroup { year, watched: first.is_watched, items: chunk });
    }
    groups
}

fn map_rows(items: &[&WatchlistItem], custom: bool, group_deferred: bool, rendered_rows: &mut usize) -> Vec<Row> {
    items
        .iter()
        .map(|item| {
            let deferred = !group_deferred && *rendered_rows >= ABOVE_THE_FOLD_ROWS;
            *rendered_rows += 1;
            Row::from_item(item, custom, deferred)
        })
        .collect()
}

fn build_run(
    items: &[&WatchlistItem],

    collapsed: bool,

    custom: bool,

    span: Option<WatchedSpan>,

    expanded_item_ids: &[i64],

    group_deferred: bool,

    rendered_rows: &mut usize,
) -> (Run, usize) {
    if !collapsed {
        let rows = map_rows(items, custom, group_deferred, rendered_rows);
        let estimated = rows.len();
        return (Run::Visible(rows), estimated);
    }
    let item_ids: Vec<i64> = items.iter().map(|item| item.id).collect();
    let first_id = item_ids.first().copied().unwrap_or(0);
    let rows = item_ids
        .iter()
        .any(|id| expanded_item_ids.contains(id))
        .then(|| map_rows(items, custom, group_deferred, rendered_rows));
    let estimated = rows.as_ref().map_or(1, |built| built.len() + 1);
    if rows.is_none() {
        *rendered_rows += 1;
    }
    (Run::Watched(WatchedRun { first_id, item_ids, span: span.map(Box::new), rows }), estimated)
}

pub(super) fn build_sections(
    items: &[&WatchlistItem],

    custom: bool,

    unwatched: bool,

    expanded_item_ids: &[i64],
) -> TimelineSections {
    let mut rendered_rows = 0;
    let groups = group_items(items, GroupingMode::from_view(custom, unwatched));
    if custom {
        return TimelineSections::Custom(
            groups
                .into_iter()
                .map(|group| {
                    build_run(
                        &group.items,
                        unwatched && group.watched,
                        true,
                        None,
                        expanded_item_ids,
                        false,
                        &mut rendered_rows,
                    )
                    .0
                })
                .collect(),
        );
    }
    let mut sections: Vec<ReleaseSection> = Vec::new();
    for (index, group) in groups.iter().enumerate() {
        let prev_year = index.checked_sub(1).and_then(|prev| groups[prev].items.last()).map(|item| item_year_str(item));
        let next_year = groups.get(index + 1).and_then(|next| next.items.first()).map(|item| item_year_str(item));
        if unwatched
            && group.watched
            && let Some(span) = WatchedSpan::try_standalone(&group.items, prev_year, next_year)
        {
            let (run, _) =
                build_run(&group.items, true, false, Some(span), expanded_item_ids, false, &mut rendered_rows);
            sections.push(ReleaseSection::WatchedSpan(run));
            continue;
        }
        if !matches!(sections.last(), Some(ReleaseSection::Year(prev)) if prev.year == group.year) {
            let deferred = rendered_rows >= ABOVE_THE_FOLD_ROWS;
            rendered_rows += 1;
            sections.push(ReleaseSection::Year(YearGroup {
                year: group.year.clone(),
                runs: Vec::new(),
                deferred,
                estimated_rows: 1,
            }));
        }
        if let Some(ReleaseSection::Year(current)) = sections.last_mut() {
            let (run, estimated) = build_run(
                &group.items,
                unwatched && group.watched,
                false,
                None,
                expanded_item_ids,
                current.deferred,
                &mut rendered_rows,
            );
            current.estimated_rows += estimated;
            current.runs.push(run);
        }
    }
    TimelineSections::Release(sections)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::watchlists::test_item;
    use proptest::prelude::*;

    fn items_strategy() -> impl Strategy<Value = Vec<WatchlistItem>> {
        let dates = prop_oneof![
            Just(None),
            Just(Some(String::new())),
            Just(Some("2020-01-15".to_owned())),
            Just(Some("2020-09-01".to_owned())),
            Just(Some("2021-03-10".to_owned())),
            Just(Some("2024-11-20".to_owned())),
        ];
        prop::collection::vec((any::<bool>(), dates), 0..45).prop_map(|specs| {
            specs
                .into_iter()
                .enumerate()
                .map(|(index, (watched, date))| test_item(i64::try_from(index + 1).unwrap(), watched, date))
                .collect()
        })
    }

    proptest! {
        #[test]
        fn group_items_partitions_losslessly_with_maximal_adjacent_runs(items in items_strategy(), custom in any::<bool>(), unwatched in any::<bool>()) {
            let refs: Vec<&WatchlistItem> = items.iter().collect();
            let mode = GroupingMode::from_view(custom, unwatched);
            let groups = group_items(&refs, mode);
            prop_assert_eq!(groups.iter().flat_map(|g| g.items.iter().map(|i| i.id)).collect::<Vec<_>>(), items.iter().map(|i| i.id).collect::<Vec<_>>());
            for group in &groups {
                prop_assert!(!group.items.is_empty());
                for item in &group.items {
                    if unwatched { prop_assert_eq!(item.is_watched, group.watched); }
                    if matches!(mode, GroupingMode::ReleaseAll) || (matches!(mode, GroupingMode::ReleaseFoldWatched) && !group.watched) {
                        prop_assert_eq!(item_year_str(item), group.year.as_str());
                    }
                }
            }
        }
        #[test]
        fn build_sections_preserves_item_order_and_respects_unwatched_and_expanded_ids(
            items in items_strategy(), custom in any::<bool>(), unwatched in any::<bool>(), expanded_mask in prop::collection::vec(any::<bool>(), 0..45),
        ) {
            let refs: Vec<&WatchlistItem> = items.iter().collect();
            let expanded: Vec<i64> = items.iter().zip(expanded_mask.iter().copied().chain(std::iter::repeat(false))).filter_map(|(item, keep)| keep.then_some(item.id)).collect();
            let sections = build_sections(&refs, custom, unwatched, &expanded);
            let all_runs: Vec<&Run> = match &sections {
                TimelineSections::Custom(runs) => { prop_assert!(custom); runs.iter().collect() }
                TimelineSections::Release(sections) => {
                    prop_assert!(!custom);
                    for pair in sections.windows(2) {
                        if let (ReleaseSection::Year(left), ReleaseSection::Year(right)) = (&pair[0], &pair[1]) { prop_assert_ne!(&left.year, &right.year); }
                        let adjacent_spans = matches!((&pair[0], &pair[1]), (ReleaseSection::WatchedSpan(_), ReleaseSection::WatchedSpan(_)));
                        prop_assert!(!adjacent_spans);
                    }
                    sections.iter().flat_map(|s| match s { ReleaseSection::Year(g) => g.runs.as_slice(), ReleaseSection::WatchedSpan(r) => std::slice::from_ref(r) }).collect()
                }
            };
            let flattened: Vec<i64> = all_runs.iter().flat_map(|r| match r { Run::Visible(rows) => rows.iter().map(|row| row.id).collect::<Vec<_>>(), Run::Watched(w) => w.item_ids.clone() }).collect();
            prop_assert_eq!(flattened, items.iter().map(|i| i.id).collect::<Vec<_>>());
            for run in all_runs {
                if !unwatched { prop_assert!(!run.is_watched()); }
                else if let Run::Watched(watched) = run {
                    prop_assert_eq!(watched.rows.is_some(), watched.item_ids.iter().any(|id| expanded.contains(id)));
                    prop_assert_eq!(watched.first_id, watched.item_ids[0]);
                }
            }
        }
    }
}
