use super::super::WatchlistItem;
use super::super::format::{display_year, format_count};
use super::Row;
use super::span::{WatchedSpan, item_year_str, watched_span_meta};

pub(super) const ABOVE_THE_FOLD_ROWS: usize = 15;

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
    pub(super) span: Option<Box<WatchedSpan>>,
    pub(super) rows: Option<Vec<Row>>,
}

impl Run {
    pub(super) fn is_watched(&self) -> bool {
        matches!(self.kind, RunKind::Watched(_))
    }

    pub(super) fn span(&self) -> Option<&WatchedSpan> {
        match &self.kind {
            RunKind::Watched(watched) => watched.span.as_deref(),
            RunKind::Visible(_) => None,
        }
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
}

pub(super) struct ItemGroup<'a> {
    pub(super) year: String,
    pub(super) watched: bool,
    pub(super) items: Vec<&'a WatchlistItem>,
}

/// Splits adjacent items on watched state and on release year unless folding watched spans.
pub(super) fn group_items<'a>(
    items: &[&'a WatchlistItem],
    release_mode: bool,
    fold_watched: bool,
) -> Vec<ItemGroup<'a>> {
    let mut iter = items.iter().copied().peekable();
    let mut groups = Vec::new();
    while let Some(first) = iter.next() {
        let watched = first.is_watched;
        let year = item_year(first);
        let mut chunk = vec![first];
        while let Some(next) = iter.next_if(|item| {
            (!fold_watched || item.is_watched == watched)
                && ((fold_watched && watched) || !release_mode || item_year_str(item) == year)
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
    items: &[&WatchlistItem],
    collapsed: bool,
    custom: bool,
    span: Option<WatchedSpan>,
    expanded_item_ids: &[i64],
    group_deferred: bool,
    rendered_rows: &mut usize,
) -> (Run, usize) {
    if collapsed {
        let item_ids: Vec<i64> = items.iter().map(|item| item.id).collect();
        let first_id = item_ids.first().copied().unwrap_or(0);
        let eager = item_ids.iter().any(|id| expanded_item_ids.contains(id));
        let rows = eager.then(|| {
            items
                .iter()
                .map(|item| {
                    let deferred = !group_deferred && *rendered_rows >= ABOVE_THE_FOLD_ROWS;
                    *rendered_rows += 1;
                    Row::from_item(item, custom, deferred)
                })
                .collect::<Vec<_>>()
        });
        let estimated = rows.as_ref().map_or(1, |built| built.len() + 1);
        if rows.is_none() {
            *rendered_rows += 1;
        }
        return (
            Run {
                kind: RunKind::Watched(WatchedRun {
                    first_id,
                    item_ids,
                    span: span.map(Box::new),
                    rows,
                }),
            },
            estimated,
        );
    }
    let rows: Vec<Row> = items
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
        let runs = group_items(items, false, unwatched)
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
            .collect();
        return TimelineSections::Custom(runs);
    }
    let groups = group_items(items, true, unwatched);
    let mut sections: Vec<ReleaseSection> = Vec::new();
    for (index, group) in groups.iter().enumerate() {
        let prev_year = index
            .checked_sub(1)
            .and_then(|previous| groups[previous].items.last())
            .map(|item| item_year_str(item));
        let next_year = groups
            .get(index + 1)
            .and_then(|next| next.items.first())
            .map(|item| item_year_str(item));
        if unwatched
            && group.watched
            && let Some(span) = watched_span_meta(&group.items, prev_year, next_year)
        {
            let (run, _) = build_run(
                &group.items,
                true,
                false,
                Some(span),
                expanded_item_ids,
                false,
                &mut rendered_rows,
            );
            sections.push(ReleaseSection::WatchedSpan(run));
            continue;
        }
        let needs_new = !matches!(sections.last(), Some(ReleaseSection::Year(previous)) if previous.year == group.year);
        if needs_new {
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
#[path = "runs_tests.rs"]
mod tests;
