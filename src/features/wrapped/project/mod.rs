//! Pure-Rust projection from append-only consumption events into a year-in-review report.

mod metrics;
#[cfg(test)]
mod tests;

use super::model::*;
use crate::database::entities::{
    consumption_event_type::ConsumptionEventType, consumption_events, media_type::MediaType,
};
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, NaiveDateTime, Utc};
use std::collections::{BTreeMap, HashSet};

const MIN_CADENCE_ITEMS: usize = 3;
const MIN_ACTIVE_MONTHS: usize = 2;

pub(super) const SHORT_MONTHS: [&str; 12] =
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
pub(super) const FULL_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

pub fn parse_utc_timestamp(raw: &str) -> Option<DateTime<Utc>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(parsed) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(parsed.with_timezone(&Utc));
    }
    for pattern in ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S"] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(trimmed, pattern) {
            return Some(DateTime::from_naive_utc_and_offset(naive, Utc));
        }
    }
    NaiveDate::parse_from_str(trimmed, "%Y-%m-%d")
        .ok()
        .and_then(|date| date.and_hms_opt(0, 0, 0))
        .map(|naive| DateTime::from_naive_utc_and_offset(naive, Utc))
}

pub fn local_date_for(timestamp: DateTime<Utc>, offset: FixedOffset) -> NaiveDate {
    timestamp.with_timezone(&offset).date_naive()
}

pub fn parse_release_year(raw: Option<&str>) -> Option<i32> {
    let prefix = raw?.trim().split('-').next()?;
    (prefix.len() == 4 && prefix.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| prefix.parse::<i32>().ok().filter(|&year| (1880..=2100).contains(&year)))
        .flatten()
}

pub fn format_local_date(date: NaiveDate) -> String {
    let month = FULL_MONTHS.get(date.month0() as usize).copied().unwrap_or("");
    format!("{month} {}, {}", date.day(), date.year())
}

pub fn format_short_local_date(date: NaiveDate) -> String {
    let month = SHORT_MONTHS.get(date.month0() as usize).copied().unwrap_or("");
    format!("{month} {}, {}", date.day(), date.year())
}

pub fn project_year(
    events: &[consumption_events::Model],
    intake_works: &[IntakeWork],
    completed_parents: &[CompletedParentRef],
    year: i32,
    offset: FixedOffset,
    origin: WrappedOrigin,
) -> WrappedReport {
    let compensated_ids = resolve_compensated_event_ids(events);
    let active_in_year: Vec<(&consumption_events::Model, DateTime<Utc>, NaiveDate)> = events
        .iter()
        .filter(|event| !compensated_ids.contains(&event.id))
        .filter_map(|event| {
            let utc = event.occurred_at.as_deref().and_then(parse_utc_timestamp)?;
            let local = local_date_for(utc, offset);
            (local.year() == year).then_some((event, utc, local))
        })
        .collect();

    let (items, watched_watchlists, watched_event_intake) = project_consumed_items(&active_in_year, year, offset);
    let grain = metrics::compute_grain(&items, &active_in_year);
    let top_mediums = metrics::compute_top_mediums(&items, &grain);
    let (monthly_cadence, peak_month, active_months) = metrics::compute_monthly_cadence(&items);
    let eras = metrics::compute_eras(&items);
    let completed_watchlists = metrics::project_completed_watchlists(&active_in_year);
    let completed_watchlist_ids: HashSet<i64> = completed_watchlists.iter().map(|entry| entry.watchlist_id).collect();
    let completed_shows =
        metrics::project_completed_shows(&active_in_year, completed_parents, &completed_watchlist_ids);
    let intake_count = metrics::count_yearly_intake(intake_works, &watched_event_intake, year, offset);
    let longest_cycle_time = metrics::compute_longest_cycle_time(&items, &active_in_year, offset);
    let rotation = metrics::compute_rotation_highlights(&active_in_year, &watched_watchlists, &completed_watchlist_ids);
    let throughput_count = items.len();
    let flow = FlowMetrics {
        intake_count,
        throughput_count,
        net_backlog_delta: intake_count as i64 - throughput_count as i64,
        longest_cycle_time,
        rotation,
    };
    let deck_cards =
        build_deck_cards(&grain, &top_mediums, active_months, &eras, &completed_watchlists, &completed_shows, &flow);

    WrappedReport {
        year,
        timezone_offset_seconds: offset.local_minus_utc(),
        origin,
        grain,
        top_mediums,
        monthly_cadence,
        peak_month,
        eras,
        completed_watchlists,
        completed_shows,
        flow,
        deck_cards,
        items,
    }
}

pub fn available_years(
    events: &[consumption_events::Model],
    frozen_years: &[i32],
    current_year: i32,
    offset: FixedOffset,
) -> Vec<i32> {
    let compensated = resolve_compensated_event_ids(events);
    let mut years: BTreeMap<i32, ()> = BTreeMap::new();
    years.insert(current_year, ());
    for &year in frozen_years {
        years.insert(year, ());
    }
    for event in events {
        if compensated.contains(&event.id) {
            continue;
        }
        if let Some(utc) = event.occurred_at.as_deref().and_then(parse_utc_timestamp) {
            years.insert(local_date_for(utc, offset).year(), ());
        }
    }
    years.into_keys().rev().collect()
}

fn resolve_compensated_event_ids(events: &[consumption_events::Model]) -> HashSet<i64> {
    let mut compensated = HashSet::new();
    let mut active_watches: Vec<&consumption_events::Model> = Vec::new();
    let mut active_skips: Vec<&consumption_events::Model> = Vec::new();
    let mut active_completions: Vec<&consumption_events::Model> = Vec::new();

    for event in events {
        match event.event_type {
            ConsumptionEventType::ItemWatched => active_watches.push(event),
            ConsumptionEventType::WatchlistSkipped => active_skips.push(event),
            ConsumptionEventType::WatchlistCompleted => active_completions.push(event),
            ConsumptionEventType::ItemUnwatched => {
                if let Some(target) = event.compensates_event_id {
                    compensated.insert(target);
                } else if let Some(pos) = active_watches.iter().rposition(|candidate| {
                    !compensated.contains(&candidate.id)
                        && ((candidate.watchlist_id == event.watchlist_id && candidate.item_id == event.item_id)
                            || (candidate.canonical_work_key.is_some()
                                && candidate.canonical_work_key == event.canonical_work_key))
                }) {
                    compensated.insert(active_watches[pos].id);
                }
            }
            ConsumptionEventType::WatchlistSkipUndone => {
                if let Some(target) = event.compensates_event_id {
                    compensated.insert(target);
                } else if let Some(pos) = active_skips.iter().rposition(|candidate| {
                    !compensated.contains(&candidate.id) && candidate.watchlist_id == event.watchlist_id
                }) {
                    compensated.insert(active_skips[pos].id);
                }
            }
            ConsumptionEventType::WatchlistUncompleted => {
                if let Some(target) = event.compensates_event_id {
                    compensated.insert(target);
                } else if let Some(pos) = active_completions.iter().rposition(|candidate| {
                    !compensated.contains(&candidate.id) && candidate.watchlist_id == event.watchlist_id
                }) {
                    compensated.insert(active_completions[pos].id);
                }
            }
            ConsumptionEventType::WatchlistPaused | ConsumptionEventType::WatchlistResumed => {}
        }
    }
    compensated
}

fn project_consumed_items(
    active: &[(&consumption_events::Model, DateTime<Utc>, NaiveDate)],
    year: i32,
    offset: FixedOffset,
) -> (Vec<ConsumedEntry>, HashSet<i64>, Vec<IntakeWork>) {
    let mut seen_works: HashSet<String> = HashSet::new();
    let mut watched_watchlists: HashSet<i64> = HashSet::new();
    let mut intake_from_events = Vec::new();
    let mut entries = Vec::new();

    for &(event, utc, local) in active {
        if event.event_type != ConsumptionEventType::ItemWatched {
            continue;
        }
        let Some(media_type) = event.media_type else {
            continue;
        };
        let work_key = event.canonical_work_key.clone().unwrap_or_else(|| format!("event:{}", event.id));
        if let Some(added_at) = event.item_added_at.as_deref()
            && let Some(added_utc) = parse_utc_timestamp(added_at)
            && local_date_for(added_utc, offset).year() == year
        {
            intake_from_events.push(IntakeWork {
                canonical_work_key: work_key.clone(),
                media_type,
                added_at: added_at.to_owned(),
            });
        }
        watched_watchlists.insert(event.watchlist_id);
        if !seen_works.insert(work_key.clone()) {
            continue;
        }
        let cycle_days = event
            .item_added_at
            .as_deref()
            .and_then(parse_utc_timestamp)
            .filter(|added| utc >= *added)
            .map(|added| (utc - added).num_days());
        let runtime_minutes =
            media_carries_screen_runtime(media_type).then(|| event.runtime.filter(|&minutes| minutes > 0)).flatten();
        entries.push(ConsumedEntry {
            canonical_work_key: work_key,
            event_id: event.id,
            media_type,
            title: event.title.clone().unwrap_or_else(|| "Untitled".to_owned()),
            parent_title: event.parent_title.clone().filter(|value| !value.trim().is_empty()),
            sequence_label: sequence_label(event, media_type),
            watchlist_id: event.watchlist_id,
            watchlist_name: event.watchlist_name.clone(),
            poster_path: event.poster_path.clone().filter(|value| !value.trim().is_empty()),
            release_date: event.release_date.clone().filter(|value| !value.trim().is_empty()),
            release_year: parse_release_year(event.release_date.as_deref()),
            runtime_minutes,
            occurred_at: event.occurred_at.clone().unwrap_or_default(),
            occurred_date_label: format_short_local_date(local),
            occurred_month: local.month() as u8,
            cycle_days,
        });
    }
    entries.sort_by(|left, right| {
        right.occurred_at.cmp(&left.occurred_at).then_with(|| right.event_id.cmp(&left.event_id))
    });
    (entries, watched_watchlists, intake_from_events)
}

fn sequence_label(event: &consumption_events::Model, media_type: MediaType) -> String {
    let episode = event.episode.as_deref().map(str::trim).unwrap_or("");
    if episode.is_empty() || media_type == MediaType::Movie {
        return String::new();
    }
    match media_type {
        MediaType::Comic => format!("Issue #{episode}"),
        MediaType::Manga => format!("Ch. {episode}"),
        MediaType::Episode | MediaType::Anime => match event.season {
            Some(season) => format!("S{season} E{episode}"),
            None => format!("Ep. {episode}"),
        },
        _ => String::new(),
    }
}

fn build_deck_cards(
    grain: &MediaGrainSummary,
    top_mediums: &[MediumBreakdown],
    active_months: usize,
    eras: &Option<EraHighlight>,
    completed_watchlists: &[CompletedWatchlistHighlight],
    completed_shows: &[CompletedShowHighlight],
    flow: &FlowMetrics,
) -> Vec<HighlightDeckCard> {
    let mut cards = Vec::with_capacity(8);
    if grain.total_items > 0 {
        cards.push(HighlightDeckCard::YearOverview);
    }
    if grain.total_items > 0 && (grain.screen_runtime_minutes > 0 || top_mediums.len() >= 2) {
        cards.push(HighlightDeckCard::MediumsAndRuntime);
    }
    if grain.total_items >= MIN_CADENCE_ITEMS && active_months >= MIN_ACTIVE_MONTHS {
        cards.push(HighlightDeckCard::MonthlyCadence);
    }
    if eras.is_some() {
        cards.push(HighlightDeckCard::ErasByReleaseDate);
    }
    if !completed_watchlists.is_empty() || !completed_shows.is_empty() {
        cards.push(HighlightDeckCard::CompletedMilestones);
    }
    if flow.intake_count > 0 || flow.throughput_count > 0 {
        cards.push(HighlightDeckCard::QueueFlow);
    }
    if flow.longest_cycle_time.is_some() {
        cards.push(HighlightDeckCard::LongestCycleTime);
    }
    if flow.rotation.is_some() {
        cards.push(HighlightDeckCard::RotationPulse);
    }
    cards
}
