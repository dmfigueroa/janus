use super::super::WatchlistItem;
use super::super::format::{display_year, format_count};
use super::Row;

pub(super) const ABOVE_THE_FOLD_ROWS: usize = 15;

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
    Release(Vec<YearGroup>),
}

impl TimelineSections {
    pub(super) fn is_empty(&self) -> bool {
        match self {
            Self::Custom(runs) => runs.is_empty(),
            Self::Release(groups) => groups.is_empty(),
        }
    }

    pub(super) fn custom_runs(&self) -> &[Run] {
        match self {
            Self::Custom(runs) => runs,
            Self::Release(_) => &[],
        }
    }

    pub(super) fn year_groups(&self) -> &[YearGroup] {
        match self {
            Self::Custom(_) => &[],
            Self::Release(groups) => groups,
        }
    }

    pub(super) fn find_row(&self, predicate: impl Fn(&Row) -> bool) -> Option<&Row> {
        match self {
            Self::Custom(runs) => runs.iter().flat_map(Run::rows).find(|row| predicate(row)),
            Self::Release(groups) => groups
                .iter()
                .flat_map(|group| group.runs.iter())
                .flat_map(Run::rows)
                .find(|row| predicate(row)),
        }
    }

    pub(super) fn default_focused_row(&self) -> Option<&Row> {
        match self {
            Self::Custom(runs) => first_unwatched_or_first(runs.iter().flat_map(Run::visible_rows)),
            Self::Release(groups) => first_unwatched_or_first(
                groups
                    .iter()
                    .flat_map(|group| group.runs.iter())
                    .flat_map(Run::visible_rows),
            ),
        }
    }
}

fn first_unwatched_or_first<'a>(
    mut rows: impl Iterator<Item = &'a Row> + Clone,
) -> Option<&'a Row> {
    rows.clone()
        .find(|row| !row.watched)
        .or_else(|| rows.next())
}

#[derive(Debug)]
pub(super) struct Run {
    pub(super) kind: RunKind,
}

#[derive(Debug)]
pub(super) enum RunKind {
    Visible(Vec<Row>),
    Watched(WatchedRun),
}

#[derive(Debug)]
pub(super) struct WatchedRun {
    pub(super) first_id: i64,
    pub(super) item_ids: Vec<i64>,
    pub(super) rows: Option<Vec<Row>>,
}

impl Run {
    pub(super) fn is_watched(&self) -> bool {
        matches!(self.kind, RunKind::Watched(_))
    }

    pub(super) fn is_open(&self) -> bool {
        matches!(
            self.kind,
            RunKind::Watched(WatchedRun { rows: Some(_), .. })
        )
    }

    pub(super) fn is_lazy(&self) -> bool {
        matches!(self.kind, RunKind::Watched(WatchedRun { rows: None, .. }))
    }

    pub(super) fn first_id(&self) -> i64 {
        match &self.kind {
            RunKind::Watched(watched) => watched.first_id,
            RunKind::Visible(rows) => rows.first().map_or(0, |row| row.id),
        }
    }

    pub(super) fn item_count(&self) -> usize {
        match &self.kind {
            RunKind::Visible(rows) => rows.len(),
            RunKind::Watched(watched) => watched.item_ids.len(),
        }
    }

    pub(super) fn count_label(&self) -> String {
        format_count(self.item_count())
    }

    pub(super) fn item_ids_csv(&self) -> String {
        match &self.kind {
            RunKind::Watched(watched) => watched
                .item_ids
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join(","),
            RunKind::Visible(_) => String::new(),
        }
    }

    pub(super) fn rows(&self) -> &[Row] {
        match &self.kind {
            RunKind::Visible(rows) => rows,
            RunKind::Watched(watched) => watched.rows.as_deref().unwrap_or(&[]),
        }
    }

    pub(super) fn visible_rows(&self) -> &[Row] {
        match &self.kind {
            RunKind::Visible(rows) => rows,
            RunKind::Watched(_) => &[],
        }
    }
}

pub(super) struct ItemGroup<'a> {
    pub(super) year: String,
    pub(super) watched: bool,
    pub(super) items: Vec<&'a WatchlistItem>,
}

/// Splits adjacent items on watched state, and on release year in release mode.
pub(super) fn group_items<'a>(
    items: &[&'a WatchlistItem],
    release_mode: bool,
) -> Vec<ItemGroup<'a>> {
    let mut iter = items.iter().copied().peekable();
    let mut groups = Vec::new();
    while let Some(first) = iter.next() {
        let watched = first.is_watched;
        let year = item_year(first);
        let mut chunk = vec![first];
        while let Some(next) = iter.next_if(|item| {
            item.is_watched == watched && (!release_mode || item_year(item) == year)
        }) {
            chunk.push(next);
        }
        groups.push(ItemGroup {
            year,
            watched,
            items: chunk,
        });
    }
    groups
}

fn item_year(item: &WatchlistItem) -> String {
    display_year(item.release_date.as_deref().unwrap_or(""))
}

fn build_run(
    group: ItemGroup<'_>,
    custom: bool,
    unwatched: bool,
    expanded_item_ids: &[i64],
    group_deferred: bool,
    rendered_rows: &mut usize,
) -> (Run, usize) {
    if unwatched && group.watched {
        let item_ids: Vec<i64> = group.items.iter().map(|item| item.id).collect();
        let first_id = item_ids.first().copied().unwrap_or(0);
        let eager = item_ids.iter().any(|id| expanded_item_ids.contains(id));
        let rows = eager.then(|| {
            group
                .items
                .iter()
                .map(|item| {
                    let deferred = !group_deferred && *rendered_rows >= ABOVE_THE_FOLD_ROWS;
                    *rendered_rows += 1;
                    Row::from_item(item, custom, deferred)
                })
                .collect::<Vec<_>>()
        });
        let estimated = rows.as_ref().map_or(1, |items| items.len() + 1);
        if rows.is_none() {
            *rendered_rows += 1;
        }
        return (
            Run {
                kind: RunKind::Watched(WatchedRun {
                    first_id,
                    item_ids,
                    rows,
                }),
            },
            estimated,
        );
    }
    let rows: Vec<Row> = group
        .items
        .iter()
        .map(|item| {
            let deferred = !group_deferred && *rendered_rows >= ABOVE_THE_FOLD_ROWS;
            *rendered_rows += 1;
            Row::from_item(item, custom, deferred)
        })
        .collect();
    let estimated = rows.len();
    (
        Run {
            kind: RunKind::Visible(rows),
        },
        estimated,
    )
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
                build_run(
                    group,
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
    let mut groups: Vec<YearGroup> = Vec::new();
    for group in group_items(items, true) {
        let starts_new_year = groups
            .last()
            .is_none_or(|previous| previous.year != group.year);
        if starts_new_year {
            let deferred = rendered_rows >= ABOVE_THE_FOLD_ROWS;
            rendered_rows += 1;
            groups.push(YearGroup {
                year: group.year.clone(),
                runs: Vec::new(),
                deferred,
                estimated_rows: 1,
            });
        }
        if let Some(current) = groups.last_mut() {
            let (run, estimated) = build_run(
                group,
                false,
                unwatched,
                expanded_item_ids,
                current.deferred,
                &mut rendered_rows,
            );
            current.estimated_rows += estimated;
            current.runs.push(run);
        }
    }
    TimelineSections::Release(groups)
}
