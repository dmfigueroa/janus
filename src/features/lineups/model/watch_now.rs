use super::LineupReference;
use super::rotation::{Admission, RotationQueue};
use crate::database::entities::lineups;
use crate::features::lineups::storage::{self, StoredLineup};
use crate::features::watchlists::{CooldownCutoff, WatchlistSummary, Watchlists, summaries_by_ids};
use sea_orm::{ConnectionTrait, DbErr, TransactionTrait};
use std::collections::HashMap;

pub(crate) const FEATURED_LIMIT: usize = 3;
pub(crate) const UPCOMING_LIMIT: usize = 6;

pub(crate) fn watch_now_key(reference: LineupReference) -> String {
    match reference {
        LineupReference::System(system_key) => format!("system-{}", system_key.as_str()),
        LineupReference::Custom(id) => format!("custom-{id}"),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum WatchNow {
    Empty,
    Stage(StagedLineup),
    Picker(Vec<LineupPreview>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct StagedLineup {
    pub identity: lineups::Model,
    pub reference: LineupReference,
    pub next_up: Vec<WatchlistSummary>,
    pub has_more: bool,
    pub other_lineups_visible: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LineupPreview {
    pub identity: lineups::Model,
    pub reference: LineupReference,
    pub eligible_count: usize,
    pub next_up: Vec<WatchlistSummary>,
}

impl WatchNow {
    pub async fn load(lists: &Watchlists, selected_key: Option<&str>) -> Result<Self, DbErr> {
        storage::ensure_system_lineups_seeded(&lists.0).await?;
        let transaction = lists.0.begin().await?;
        let cutoff = CooldownCutoff::read(&transaction).await?;
        let enabled = storage::configured_lineups(&transaction)
            .await?
            .into_iter()
            .filter(|entry| entry.identity().enabled)
            .collect::<Vec<_>>();
        let selected = selected_key.and_then(|key| {
            enabled
                .iter()
                .find(|entry| watch_now_key(entry.reference()) == key.trim())
        });
        let watch_now = match selected {
            Some(selected) => {
                match StagedLineup::try_for_selected(&transaction, &cutoff, &enabled, selected)
                    .await?
                {
                    Some(staged) => Self::Stage(staged),
                    None => Self::load_without_selection(&transaction, &cutoff, enabled).await?,
                }
            }
            None => Self::load_without_selection(&transaction, &cutoff, enabled).await?,
        };
        transaction.commit().await?;
        Ok(watch_now)
    }

    async fn load_without_selection<C: ConnectionTrait>(
        database: &C,
        cutoff: &CooldownCutoff,
        enabled: Vec<StoredLineup>,
    ) -> Result<Self, DbErr> {
        let mut queues = RotationQueue::load_all(database, cutoff, UPCOMING_LIMIT).await?;
        let mut visible = enabled
            .into_iter()
            .filter_map(|entry| {
                let queue = queues.remove(&entry.identity().id)?;
                Some((entry, queue))
            })
            .collect::<Vec<_>>();
        if visible.is_empty() {
            return Ok(Self::Empty);
        }
        if let [(entry, queue)] = visible.as_slice() {
            return Ok(Self::Stage(StagedLineup {
                identity: entry.identity().clone(),
                reference: entry.reference(),
                next_up: summaries_by_ids(database, &queue.watchlist_ids).await?,
                has_more: queue.eligible_count > UPCOMING_LIMIT,
                other_lineups_visible: false,
            }));
        }
        for (_, queue) in &mut visible {
            queue.watchlist_ids.truncate(FEATURED_LIMIT);
        }
        let mut shown = visible
            .iter()
            .flat_map(|(_, queue)| &queue.watchlist_ids)
            .copied()
            .collect::<Vec<_>>();
        shown.sort_unstable();
        shown.dedup();
        let summaries = summaries_by_ids(database, &shown).await?;
        let summaries_by_id = summaries
            .iter()
            .map(|summary| (summary.watchlist.id, summary))
            .collect::<HashMap<_, _>>();
        Ok(
            Self::Picker(
                visible
                    .into_iter()
                    .map(|(entry, queue)| {
                        let reference = entry.reference();
                        let (StoredLineup::System { identity, .. }
                        | StoredLineup::Custom { identity }) = entry;
                        LineupPreview {
                            identity,
                            reference,
                            eligible_count: queue.eligible_count,
                            next_up: queue
                                .watchlist_ids
                                .iter()
                                .filter_map(|id| {
                                    summaries_by_id.get(id).map(|summary| (*summary).clone())
                                })
                                .collect(),
                        }
                    })
                    .collect(),
            ),
        )
    }
}

impl StagedLineup {
    async fn try_for_selected<C: ConnectionTrait>(
        database: &C,
        cutoff: &CooldownCutoff,
        enabled: &[StoredLineup],
        selected: &StoredLineup,
    ) -> Result<Option<Self>, DbErr> {
        let admission: Admission = std::iter::once(selected).collect();
        let mut ids = admission
            .load_next_ids(database, cutoff, UPCOMING_LIMIT + 1)
            .await?;
        if ids.is_empty() {
            return Ok(None);
        }
        let has_more = ids.len() > UPCOMING_LIMIT;
        ids.truncate(UPCOMING_LIMIT);
        let others: Admission = enabled
            .iter()
            .filter(|entry| entry.identity().id != selected.identity().id)
            .collect();
        let other_lineups_visible = others.has_eligible(database, cutoff).await?;
        Ok(Some(Self {
            identity: selected.identity().clone(),
            reference: selected.reference(),
            next_up: summaries_by_ids(database, &ids).await?,
            has_more,
            other_lineups_visible,
        }))
    }
}
