use super::super::model::*;
use crate::database::entities::{
    consumption_event_type::ConsumptionEventType as EventType, consumption_events::Model as Event,
};
use chrono::{DateTime, Utc};
use std::collections::{BTreeMap, HashMap, HashSet};

pub(crate) struct CompensationEvent<'a> {
    pub(crate) id: i64,
    pub(crate) event_type: EventType,
    pub(crate) compensates_event_id: Option<i64>,
    pub(crate) watchlist_id: i64,
    pub(crate) item_id: Option<i64>,
    pub(crate) canonical_work_key: Option<&'a str>,
}

type OpenEventStack = Vec<(usize, i64)>;

fn latest_uncompensated_event(
    stack: Option<&mut OpenEventStack>,
    compensated_ids: &HashSet<i64>,
) -> Option<(usize, i64)> {
    let entries = stack?;
    while let Some(&(_, event_id)) = entries.last() {
        if !compensated_ids.contains(&event_id) {
            return Some(entries[entries.len() - 1]);
        }
        entries.pop();
    }
    None
}

pub(crate) fn resolve_compensated_event_ids<'a>(
    events: impl IntoIterator<Item = CompensationEvent<'a>>,
) -> HashSet<i64> {
    let mut compensated_ids = HashSet::new();
    let mut watched_by_item: HashMap<(i64, Option<i64>), OpenEventStack> = HashMap::new();
    let mut watched_by_work_key: HashMap<&'a str, OpenEventStack> = HashMap::new();
    let mut events_by_watchlist: HashMap<(EventType, i64), OpenEventStack> = HashMap::new();

    for (position, event) in events.into_iter().enumerate() {
        match event.event_type {
            EventType::ItemWatched => {
                watched_by_item.entry((event.watchlist_id, event.item_id)).or_default().push((position, event.id));
                if let Some(work_key) = event.canonical_work_key {
                    watched_by_work_key.entry(work_key).or_default().push((position, event.id));
                }
            }
            EventType::WatchlistSkipped | EventType::WatchlistCompleted => {
                events_by_watchlist
                    .entry((event.event_type, event.watchlist_id))
                    .or_default()
                    .push((position, event.id));
            }
            EventType::ItemUnwatched => {
                let target_id = event.compensates_event_id.or_else(|| {
                    let latest_by_item = latest_uncompensated_event(
                        watched_by_item.get_mut(&(event.watchlist_id, event.item_id)),
                        &compensated_ids,
                    );
                    let latest_by_work_key = event.canonical_work_key.and_then(|work_key| {
                        latest_uncompensated_event(watched_by_work_key.get_mut(work_key), &compensated_ids)
                    });
                    latest_by_item
                        .into_iter()
                        .chain(latest_by_work_key)
                        .max_by_key(|&(entry_position, _)| entry_position)
                        .map(|(_, event_id)| event_id)
                });
                if let Some(event_id) = target_id {
                    compensated_ids.insert(event_id);
                }
            }
            EventType::WatchlistSkipUndone | EventType::WatchlistUncompleted => {
                let original_type = if event.event_type == EventType::WatchlistSkipUndone {
                    EventType::WatchlistSkipped
                } else {
                    EventType::WatchlistCompleted
                };
                let target_id = event.compensates_event_id.or_else(|| {
                    latest_uncompensated_event(
                        events_by_watchlist.get_mut(&(original_type, event.watchlist_id)),
                        &compensated_ids,
                    )
                    .map(|(_, event_id)| event_id)
                });
                if let Some(event_id) = target_id {
                    compensated_ids.insert(event_id);
                }
            }
            _ => {}
        }
    }
    compensated_ids
}

pub(crate) fn compensated_ids(events: &[Event]) -> HashSet<i64> {
    resolve_compensated_event_ids(events.iter().map(|event| CompensationEvent {
        id: event.id,
        event_type: event.event_type,
        compensates_event_id: event.compensates_event_id,
        watchlist_id: event.watchlist_id,
        item_id: event.item_id,
        canonical_work_key: event.canonical_work_key.as_deref(),
    }))
}

pub(super) fn compute_eras(items: &[ConsumedEntry]) -> Option<EraHighlight> {
    let mut dated_items = 0_usize;
    let mut counts: BTreeMap<i32, usize> = BTreeMap::new();
    let mut oldest: Option<(&str, i32)> = None;
    let mut newest: Option<(&str, i32)> = None;
    for entry in items {
        let Some(year) = entry.release_year else {
            continue;
        };
        dated_items += 1;
        *counts.entry(if year < 1970 { 1960 } else { (year / 10) * 10 }).or_default() += 1;
        if oldest.is_none_or(|(best_title, best_year)| {
            year.cmp(&best_year).then_with(|| entry.title.as_str().cmp(best_title)).is_lt()
        }) {
            oldest = Some((entry.title.as_str(), year));
        }
        if newest.is_none_or(|(best_title, best_year)| {
            year.cmp(&best_year).then_with(|| best_title.cmp(entry.title.as_str())).is_gt()
        }) {
            newest = Some((entry.title.as_str(), year));
        }
    }
    if dated_items < 3 {
        return None;
    }
    let buckets: Vec<_> =
        counts.into_iter().map(|(k, c)| (if k < 1970 { "Pre-1970s".into() } else { format!("{k}s") }, c)).collect();
    let dominant_decade = buckets.iter().max_by(|l, r| l.1.cmp(&r.1).then_with(|| l.0.cmp(&r.0)))?.0.clone();
    let (oldest_title, oldest_year) = oldest?;
    let (newest_title, newest_year) = newest?;
    Some(EraHighlight {
        dominant_decade,
        dated_items,
        buckets,
        oldest: (oldest_title.to_owned(), oldest_year),
        newest: (newest_title.to_owned(), newest_year),
    })
}

fn bump_count(map: &mut HashMap<i64, (String, usize)>, watchlist_id: i64, watchlist_name: &str) {
    let entry = map.entry(watchlist_id).or_insert_with(|| (watchlist_name.to_owned(), 0));
    entry.0.clear();
    entry.0.push_str(watchlist_name);
    entry.1 += 1;
}

pub(super) fn compute_rotation(
    events: &[(EventType, i64, String, DateTime<Utc>)],
    watched: &HashSet<i64>,
    completed: &HashSet<i64>,
) -> Option<RotationHighlights> {
    let (mut skips, mut pauses, mut pause_start, mut resumed) =
        (HashMap::new(), HashMap::new(), HashMap::new(), Vec::new());
    let (mut total_skips, mut total_pauses, mut total_resumes, mut longest_pause) = (0, 0, 0, None::<(String, i64)>);
    for (event_type, watchlist_id, watchlist_name, utc) in events {
        match event_type {
            EventType::WatchlistSkipped => {
                total_skips += 1;
                bump_count(&mut skips, *watchlist_id, watchlist_name);
            }
            EventType::WatchlistPaused => {
                total_pauses += 1;
                bump_count(&mut pauses, *watchlist_id, watchlist_name);
                pause_start.insert(*watchlist_id, (watchlist_name.clone(), *utc));
            }
            EventType::WatchlistResumed => {
                total_resumes += 1;
                resumed.push((*watchlist_id, watchlist_name.clone()));
                if let Some((name, start)) = pause_start.remove(watchlist_id) {
                    let days = (*utc - start).num_days();
                    if days >= 1 && longest_pause.as_ref().is_none_or(|(_, best)| days > *best) {
                        longest_pause = Some((name, days));
                    }
                }
            }
            _ => {}
        }
    }
    let top = |m: HashMap<i64, (String, usize)>| {
        m.into_values().max_by(|(ln, lc), (rn, rc)| lc.cmp(rc).then_with(|| rn.cmp(ln)))
    };
    let (most_skipped, most_paused) =
        ((total_skips >= 2).then(|| top(skips)).flatten(), (total_pauses > 0).then(|| top(pauses)).flatten());
    let comeback_watchlist =
        resumed.into_iter().find(|(id, _)| completed.contains(id) || watched.contains(id)).map(|(_, n)| n);
    (most_skipped.is_some() || total_pauses > 0 || total_resumes > 0).then_some(RotationHighlights {
        total_skips,
        most_skipped,
        total_pauses,
        total_resumes,
        most_paused,
        longest_pause,
        comeback_watchlist,
    })
}
