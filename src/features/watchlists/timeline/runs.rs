use super::super::WatchlistItem;
use super::super::format::format_count;
use super::Row;
use super::span::{COLLAPSE_FOOTER_MIN_ITEMS, WatchedSpanMeta, WatchedSubGroup, item_year};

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
            Self::Custom(runs) => runs.iter().find_map(|run| run.find_row(&predicate)),
            Self::Release(sections) => sections.iter().find_map(|section| match section {
                ReleaseSection::Year(group) => {
                    group.runs.iter().find_map(|run| run.find_row(&predicate))
                }
                ReleaseSection::WatchedSpan(run) => run.find_row(&predicate),
            }),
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
pub(super) enum WatchedRunBody {
    Lazy,
    Rows(Vec<Row>),
    YearGroups(Vec<WatchedSubGroup>),
}

#[derive(Debug)]
pub(super) struct WatchedRun {
    pub(super) first_id: i64,
    pub(super) item_ids: Vec<i64>,
    pub(super) span: Option<Box<WatchedSpanMeta>>,
    pub(super) body: WatchedRunBody,
}

impl Run {
    pub(super) fn is_watched(&self) -> bool {
        matches!(self.kind, RunKind::Watched(_))
    }

    pub(super) fn is_span(&self) -> bool {
        matches!(
            self.kind,
            RunKind::Watched(WatchedRun { span: Some(_), .. })
        )
    }

    pub(super) fn is_open(&self) -> bool {
        matches!(
            self.kind,
            RunKind::Watched(WatchedRun {
                body: WatchedRunBody::Rows(_) | WatchedRunBody::YearGroups(_),
                ..
            })
        )
    }

    pub(super) fn is_lazy(&self) -> bool {
        matches!(
            self.kind,
            RunKind::Watched(WatchedRun {
                body: WatchedRunBody::Lazy,
                ..
            })
        )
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

    pub(super) fn range_label(&self) -> &str {
        match &self.kind {
            RunKind::Watched(WatchedRun {
                span: Some(meta), ..
            }) => &meta.range_label,
            _ => "",
        }
    }

    pub(super) fn year_count(&self) -> usize {
        match &self.kind {
            RunKind::Watched(WatchedRun {
                span: Some(meta), ..
            }) => meta.year_count,
            _ => 0,
        }
    }

    pub(super) fn bookends(&self) -> &str {
        match &self.kind {
            RunKind::Watched(WatchedRun {
                span: Some(meta), ..
            }) => &meta.bookends,
            _ => "",
        }
    }

    pub(super) fn has_collapse_footer(&self) -> bool {
        self.is_span() && self.item_count() >= COLLAPSE_FOOTER_MIN_ITEMS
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
            RunKind::Watched(WatchedRun {
                body: WatchedRunBody::Rows(rows),
                ..
            }) => rows,
            RunKind::Watched(_) => &[],
        }
    }

    pub(super) fn sub_groups(&self) -> &[WatchedSubGroup] {
        match &self.kind {
            RunKind::Watched(WatchedRun {
                body: WatchedRunBody::YearGroups(groups),
                ..
            }) => groups,
            _ => &[],
        }
    }

    fn find_row(&self, predicate: &impl Fn(&Row) -> bool) -> Option<&Row> {
        match &self.kind {
            RunKind::Visible(rows) => rows.iter().find(|row| predicate(row)),
            RunKind::Watched(WatchedRun {
                body: WatchedRunBody::Rows(rows),
                ..
            }) => rows.iter().find(|row| predicate(row)),
            RunKind::Watched(WatchedRun {
                body: WatchedRunBody::YearGroups(groups),
                ..
            }) => groups
                .iter()
                .flat_map(|group| group.rows.iter())
                .find(|row| predicate(row)),
            RunKind::Watched(WatchedRun {
                body: WatchedRunBody::Lazy,
                ..
            }) => None,
        }
    }
}

#[derive(Debug)]
pub(super) struct ItemGroup<'a> {
    pub(super) year: String,
    pub(super) watched: bool,
    pub(super) items: Vec<&'a WatchlistItem>,
}

/// Splits adjacent items on watched state, and on release year for visible runs in release mode.
/// Contiguous watched items stay merged across year boundaries so release-order timelines can
/// fold multi-year watched runs into one span.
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
            item.is_watched == watched && (watched || !release_mode || item_year(item) == year)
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

pub(super) fn build_inline_run(
    items: &[&WatchlistItem],
    watched: bool,
    custom: bool,
    unwatched: bool,
    expanded_item_ids: &[i64],
    group_deferred: bool,
    rendered_rows: &mut usize,
) -> (Run, usize) {
    if unwatched && watched {
        let item_ids: Vec<i64> = items.iter().map(|item| item.id).collect();
        let first_id = item_ids.first().copied().unwrap_or(0);
        let eager = item_ids.iter().any(|id| expanded_item_ids.contains(id));
        let (body, estimated) = if eager {
            let rows: Vec<Row> = items
                .iter()
                .map(|item| build_row(item, custom, group_deferred, rendered_rows))
                .collect();
            let count = rows.len() + 1;
            (WatchedRunBody::Rows(rows), count)
        } else {
            *rendered_rows += 1;
            (WatchedRunBody::Lazy, 1)
        };
        return (
            Run {
                kind: RunKind::Watched(WatchedRun {
                    first_id,
                    item_ids,
                    span: None,
                    body,
                }),
            },
            estimated,
        );
    }
    let rows: Vec<Row> = items
        .iter()
        .map(|item| build_row(item, custom, group_deferred, rendered_rows))
        .collect();
    let estimated = rows.len();
    (
        Run {
            kind: RunKind::Visible(rows),
        },
        estimated,
    )
}

pub(super) fn build_row(
    item: &WatchlistItem,
    custom: bool,
    group_deferred: bool,
    rendered_rows: &mut usize,
) -> Row {
    let deferred = !group_deferred && *rendered_rows >= ABOVE_THE_FOLD_ROWS;
    *rendered_rows += 1;
    Row::from_item(item, custom, deferred)
}

#[cfg(test)]
#[path = "runs_tests.rs"]
mod tests;
