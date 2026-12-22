//! Pure-Rust projection from append-only consumption events into a year-in-review report.

mod helpers;
#[cfg(test)]
mod tests;

use super::model::*;
use crate::database::entities::{
    consumption_event_type::ConsumptionEventType as EventType, consumption_events::Model as Event,
    media_type::MediaType,
};
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, NaiveDateTime, Utc};
pub(crate) use helpers::{CompensationEvent, compensated_ids, resolve_compensated_event_ids};
use helpers::{compute_eras, compute_rotation};
use std::collections::{BTreeMap, HashMap, HashSet};

type ShowAcc = (String, HashSet<String>, NaiveDate, bool);

pub(crate) struct ProjectedEvent {
    pub(crate) id: i64,
    pub(crate) event_type: EventType,
    pub(crate) occurred_at: Option<String>,
    pub(crate) watchlist_id: i64,
    pub(crate) watchlist_name: String,
    pub(crate) canonical_work_key: Option<String>,
    pub(crate) media_type: Option<MediaType>,
    pub(crate) title: Option<String>,
    pub(crate) parent_id: Option<String>,
    pub(crate) parent_title: Option<String>,
    pub(crate) season: Option<i64>,
    pub(crate) episode: Option<String>,
    pub(crate) poster_path: Option<String>,
    pub(crate) release_date: Option<String>,
    pub(crate) runtime: Option<i64>,
    pub(crate) item_added_at: Option<String>,
    pub(crate) watchlist_total_items: Option<i64>,
    pub(crate) is_orphan_intake: bool,
}

impl From<&Event> for ProjectedEvent {
    fn from(event: &Event) -> Self {
        Self {
            id: event.id,
            event_type: event.event_type,
            occurred_at: event.occurred_at.clone(),
            watchlist_id: event.watchlist_id,
            watchlist_name: event.watchlist_name.clone(),
            canonical_work_key: event.canonical_work_key.clone(),
            media_type: event.media_type,
            title: event.title.clone(),
            parent_id: event.parent_id.clone(),
            parent_title: event.parent_title.clone(),
            season: event.season,
            episode: event.episode.clone(),
            poster_path: event.poster_path.clone(),
            release_date: event.release_date.clone(),
            runtime: event.runtime,
            item_added_at: event.item_added_at.clone(),
            watchlist_total_items: event.watchlist_total_items,
            is_orphan_intake: false,
        }
    }
}

pub(crate) fn parent_key(parent_id: Option<&str>, parent_title: Option<&str>) -> Option<String> {
    [parent_id, parent_title].into_iter().flatten().map(str::trim).find(|v| !v.is_empty()).map(str::to_ascii_lowercase)
}

const SHORT_MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const LONG_MONTHS: [&str; 12] = [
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

fn format_short_date(date: NaiveDate) -> String {
    format!("{} {}, {}", SHORT_MONTHS[date.month0() as usize], date.day(), date.year())
}

fn format_long_date(date: NaiveDate) -> String {
    format!("{} {}, {}", LONG_MONTHS[date.month0() as usize], date.day(), date.year())
}

fn cached_short_date(cache: &mut [Option<String>], date: NaiveDate) -> String {
    let slot = date.ordinal0() as usize;
    if let Some(entry) = cache.get_mut(slot) {
        return entry.get_or_insert_with(|| format_short_date(date)).clone();
    }
    format_short_date(date)
}

fn parse_ascii_digits(bytes: &[u8]) -> Option<u32> {
    let mut value = 0_u32;
    for &byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value * 10 + u32::from(byte - b'0');
    }
    Some(value)
}

fn parse_fast_utc(raw: &str) -> Option<DateTime<Utc>> {
    let bytes = raw.as_bytes();
    if bytes.len() < 19
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !matches!(bytes[10], b'T' | b' ')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let rest = &bytes[19..];
    let nanos = if rest.is_empty() || rest == b"Z" {
        0
    } else if rest[0] == b'.' {
        let frac = rest.strip_suffix(b"Z").unwrap_or(rest);
        let digits = &frac[1..];
        if digits.is_empty() || digits.len() > 9 {
            return None;
        }
        let mut parsed = parse_ascii_digits(digits)?;
        for _ in digits.len()..9 {
            parsed *= 10;
        }
        parsed
    } else {
        return None;
    };
    let year = parse_ascii_digits(&bytes[0..4])? as i32;
    let month = parse_ascii_digits(&bytes[5..7])?;
    let day = parse_ascii_digits(&bytes[8..10])?;
    let hour = parse_ascii_digits(&bytes[11..13])?;
    let minute = parse_ascii_digits(&bytes[14..16])?;
    let second = parse_ascii_digits(&bytes[17..19])?;
    let naive = NaiveDate::from_ymd_opt(year, month, day)?.and_hms_nano_opt(hour, minute, second, nanos)?;
    Some(DateTime::from_naive_utc_and_offset(naive, Utc))
}

pub fn parse_utc_timestamp(raw: &str) -> Option<DateTime<Utc>> {
    let s = raw.trim();
    if let Some(dt) = parse_fast_utc(s) {
        return Some(dt);
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Utc));
    }
    ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S"]
        .into_iter()
        .find_map(|f| NaiveDateTime::parse_from_str(s, f).ok())
        .or_else(|| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok().and_then(|d| d.and_hms_opt(0, 0, 0)))
        .map(|n| DateTime::from_naive_utc_and_offset(n, Utc))
}

pub(crate) fn local_date(ts: DateTime<Utc>, offset: FixedOffset) -> NaiveDate {
    ts.with_timezone(&offset).date_naive()
}

pub(crate) fn collect_watched_parent_keys(
    events: &[ProjectedEvent],
    compensated: &HashSet<i64>,
    year: i32,
    offset: FixedOffset,
) -> (HashSet<(String, MediaType)>, HashSet<String>) {
    let mut watched_parents = HashSet::new();
    let mut orphan_intake = HashSet::new();
    for event in events {
        if compensated.contains(&event.id) || event.event_type != EventType::ItemWatched {
            continue;
        }
        let Some(media) = event.media_type else {
            continue;
        };
        let Some(utc) = event.occurred_at.as_deref().and_then(parse_utc_timestamp) else {
            continue;
        };
        if local_date(utc, offset).year() != year {
            continue;
        }
        if media_has_parents(media)
            && event.parent_title.as_deref().map(str::trim).is_some_and(|title| !title.is_empty())
            && let Some(key) = parent_key(event.parent_id.as_deref(), event.parent_title.as_deref())
        {
            watched_parents.insert((key, media));
        }
        if event.is_orphan_intake
            && event
                .item_added_at
                .as_deref()
                .and_then(parse_utc_timestamp)
                .is_some_and(|added_ts| local_date(added_ts, offset).year() == year)
        {
            let key = event.canonical_work_key.clone().unwrap_or_else(|| format!("event:{}", event.id));
            orphan_intake.insert(key);
        }
    }
    (watched_parents, orphan_intake)
}

pub fn project_year(
    events: &[Event],
    intake_works: &[(String, String)],
    completed_parents: &HashSet<(String, MediaType)>,
    year: i32,
    offset: FixedOffset,
    origin: WrappedOrigin,
) -> WrappedReport {
    let compensated = compensated_ids(events);
    let projected: Vec<ProjectedEvent> = events.iter().map(ProjectedEvent::from).collect();
    let mut intake_keys: HashSet<String> = intake_works
        .iter()
        .filter(|(_, added_at)| parse_utc_timestamp(added_at).is_some_and(|ts| local_date(ts, offset).year() == year))
        .map(|(key, _)| key.clone())
        .collect();
    for event in &projected {
        if compensated.contains(&event.id) || event.event_type != EventType::ItemWatched || event.media_type.is_none() {
            continue;
        }
        if event
            .occurred_at
            .as_deref()
            .and_then(parse_utc_timestamp)
            .is_none_or(|utc| local_date(utc, offset).year() != year)
        {
            continue;
        }
        if event
            .item_added_at
            .as_deref()
            .and_then(parse_utc_timestamp)
            .is_some_and(|ts| local_date(ts, offset).year() == year)
        {
            let key = event.canonical_work_key.clone().unwrap_or_else(|| format!("event:{}", event.id));
            intake_keys.insert(key);
        }
    }
    project_year_from_projected(projected, &compensated, intake_keys.len(), completed_parents, year, offset, origin)
}

pub(crate) fn project_year_from_projected(
    events: Vec<ProjectedEvent>,
    compensated: &HashSet<i64>,
    intake_count: usize,
    completed_parents: &HashSet<(String, MediaType)>,
    year: i32,
    offset: FixedOffset,
    origin: WrappedOrigin,
) -> WrappedReport {
    let mut active: Vec<(ProjectedEvent, DateTime<Utc>, NaiveDate)> = Vec::with_capacity(events.len());
    for event in events {
        if compensated.contains(&event.id) {
            continue;
        }
        let Some(utc) = event.occurred_at.as_deref().and_then(parse_utc_timestamp) else {
            continue;
        };
        let local = local_date(utc, offset);
        if local.year() == year {
            active.push((event, utc, local));
        }
    }

    let mut done_lists = HashMap::new();
    let mut rotation_events: Vec<(EventType, i64, String, DateTime<Utc>)> = Vec::new();
    for (event, utc, local) in &active {
        match event.event_type {
            EventType::WatchlistCompleted => {
                let completed = CompletedWatchlist {
                    watchlist_id: event.watchlist_id,
                    watchlist_name: event.watchlist_name.clone(),
                    total_items: event.watchlist_total_items,
                    completed_on: format_long_date(*local),
                    completed_month: local.month() as u8,
                };
                done_lists.insert(event.watchlist_id, (event.occurred_at.clone().unwrap_or_default(), completed));
            }
            EventType::WatchlistSkipped | EventType::WatchlistPaused | EventType::WatchlistResumed => {
                rotation_events.push((event.event_type, event.watchlist_id, event.watchlist_name.clone(), *utc));
            }
            _ => {}
        }
    }
    let completed_ids: HashSet<i64> = done_lists.keys().copied().collect();
    let mut done_vec: Vec<_> = done_lists.into_values().collect();
    done_vec.sort_unstable_by(|left, right| {
        right.0.cmp(&left.0).then_with(|| left.1.watchlist_name.cmp(&right.1.watchlist_name))
    });
    let completed_watchlists: Vec<_> = done_vec.into_iter().map(|(_, watchlist)| watchlist).collect();

    let (mut seen, mut watched_lists, mut items) =
        (HashSet::with_capacity(active.len()), HashSet::new(), Vec::with_capacity(active.len()));
    let mut grouped: HashMap<MediaType, (usize, HashSet<String>, i64)> = HashMap::new();
    let mut shows_acc: HashMap<(String, MediaType), ShowAcc> = HashMap::new();
    let (mut screen_runtime_minutes, mut monthly_counts, mut longest_cycle_time) =
        (0_i64, [0_usize; 12], None::<CycleTimeHighlight>);
    let mut short_date_cache: Vec<Option<String>> = vec![None; 367];

    for (event, utc, local) in active {
        let (EventType::ItemWatched, Some(media)) = (event.event_type, event.media_type) else { continue };
        let key = event.canonical_work_key.unwrap_or_else(|| format!("event:{}", event.id));
        let added_utc = event.item_added_at.as_deref().and_then(parse_utc_timestamp);
        watched_lists.insert(event.watchlist_id);
        let pkey = media_has_parents(media)
            .then(|| parent_key(event.parent_id.as_deref(), event.parent_title.as_deref()))
            .flatten();
        if let (Some(pk), Some(pt)) =
            (pkey.as_ref(), event.parent_title.as_deref().map(str::trim).filter(|v| !v.is_empty()))
        {
            let done = completed_ids.contains(&event.watchlist_id);
            let acc =
                shows_acc.entry((pk.clone(), media)).or_insert_with(|| (pt.to_owned(), HashSet::new(), local, done));
            acc.1.insert(key.clone());
            (acc.2, acc.3) = (acc.2.max(local), acc.3 | done);
        }
        if !seen.insert(key.clone()) {
            continue;
        }
        let runtime_minutes = media_carries_screen_runtime(media).then(|| event.runtime.filter(|&m| m > 0)).flatten();
        let stat = grouped.entry(media).or_default();
        stat.0 += 1;
        if media_has_parents(media) {
            stat.1.insert(pkey.unwrap_or_else(|| key.clone()));
        }
        if let Some(minutes) = runtime_minutes {
            stat.2 += minutes;
            screen_runtime_minutes += minutes;
        }
        monthly_counts[(local.month() - 1) as usize] += 1;
        let ep = event.episode.as_deref().map(str::trim).unwrap_or("");
        let sequence_label = match media {
            _ if ep.is_empty() || media == MediaType::Movie => String::new(),
            MediaType::Comic => format!("Issue #{ep}"),
            MediaType::Manga => format!("Ch. {ep}"),
            MediaType::Episode | MediaType::Anime => {
                event.season.map_or_else(|| format!("Ep. {ep}"), |season| format!("S{season} E{ep}"))
            }
            _ => String::new(),
        };
        let release_year = event
            .release_date
            .as_deref()
            .and_then(|raw| raw.trim().split('-').next())
            .filter(|part| part.len() == 4)
            .and_then(|part| part.parse::<i32>().ok())
            .filter(|&yr| (1880..=2100).contains(&yr));
        let cycle_days = added_utc.filter(|added| utc >= *added).map(|added| (utc - added).num_days());
        let entry = ConsumedEntry {
            canonical_work_key: key,
            media_type: media,
            title: event.title.unwrap_or_else(|| "Untitled".into()),
            parent_title: event.parent_title.filter(|value| !value.trim().is_empty()),
            sequence_label,
            watchlist_id: event.watchlist_id,
            watchlist_name: event.watchlist_name,
            poster_path: event.poster_path.filter(|value| !value.trim().is_empty()),
            release_year,
            runtime_minutes,
            occurred_at: event.occurred_at.unwrap_or_default(),
            occurred_date_label: cached_short_date(&mut short_date_cache, local),
            occurred_month: local.month() as u8,
            cycle_days,
        };
        if let (Some(days), Some(added_ts)) = (cycle_days.filter(|&d| d >= 1), added_utc)
            && longest_cycle_time.as_ref().is_none_or(|best| {
                days.cmp(&best.cycle_days)
                    .then_with(|| entry.occurred_at.cmp(&best.item.occurred_at))
                    .then_with(|| best.item.title.cmp(&entry.title))
                    .is_gt()
            })
        {
            longest_cycle_time = Some(CycleTimeHighlight {
                added_on: format_short_date(local_date(added_ts, offset)),
                item: entry.clone(),
                cycle_days: days,
            });
        }
        items.push(entry);
    }
    items.sort_unstable_by(|left, right| {
        right.occurred_at.cmp(&left.occurred_at).then_with(|| right.canonical_work_key.cmp(&left.canonical_work_key))
    });
    let mut mediums: Vec<_> = grouped
        .into_iter()
        .map(|(media_type, (units, parents, rt))| MediumStat {
            media_type,
            units,
            distinct_parents: media_has_parents(media_type).then_some(parents.len()),
            runtime_minutes: (media_carries_screen_runtime(media_type) && rt > 0).then_some(rt),
        })
        .collect();
    mediums.sort_unstable_by(|left, right| {
        right
            .units
            .cmp(&left.units)
            .then_with(|| media_display_label(left.media_type).cmp(media_display_label(right.media_type)))
    });
    let mut completed_shows: Vec<_> = shows_acc
        .into_iter()
        .filter_map(|((key, media_type), (parent_title, works, last, done))| {
            (done || completed_parents.contains(&(key, media_type))).then(|| CompletedShow {
                parent_title,
                media_type,
                episodes_watched: works.len(),
                completed_on: format_short_date(last),
            })
        })
        .collect();
    completed_shows.sort_unstable_by(|left, right| {
        right
            .episodes_watched
            .cmp(&left.episodes_watched)
            .then_with(|| left.parent_title.cmp(&right.parent_title))
            .then_with(|| left.media_type.as_str().cmp(right.media_type.as_str()))
    });

    let (total_items, eras) = (items.len(), compute_eras(&items));
    let flow = FlowMetrics {
        intake_count,
        throughput_count: total_items,
        net_backlog_delta: intake_count as i64 - total_items as i64,
        longest_cycle_time,
        rotation: compute_rotation(&rotation_events, &watched_lists, &completed_ids),
    };
    use HighlightDeckCard::*;
    let deck_cards = [
        (total_items > 0, YearOverview),
        (total_items > 0 && (screen_runtime_minutes > 0 || mediums.len() >= 2), MediumsAndRuntime),
        (total_items >= 3 && monthly_counts.iter().filter(|&&c| c > 0).count() >= 2, MonthlyCadence),
        (eras.is_some(), ErasByReleaseDate),
        (!completed_watchlists.is_empty() || !completed_shows.is_empty(), CompletedMilestones),
        (flow.intake_count > 0 || flow.throughput_count > 0, QueueFlow),
        (flow.longest_cycle_time.is_some(), LongestCycleTime),
        (flow.rotation.is_some(), RotationPulse),
    ]
    .into_iter()
    .filter_map(|(keep, card)| keep.then_some(card))
    .collect();

    WrappedReport {
        year,
        timezone_offset_seconds: offset.local_minus_utc(),
        origin,
        total_items,
        screen_runtime_minutes,
        mediums,
        monthly_counts,
        eras,
        completed_watchlists,
        completed_shows,
        flow,
        deck_cards,
        items,
    }
}

pub fn available_years(events: &[Event], frozen: &[i32], current_year: i32, offset: FixedOffset) -> Vec<i32> {
    let comp = compensated_ids(events);
    let mut years: BTreeMap<i32, ()> =
        [(current_year, ())].into_iter().chain(frozen.iter().map(|&y| (y, ()))).collect();
    for ts in events
        .iter()
        .filter(|e| !comp.contains(&e.id))
        .filter_map(|e| e.occurred_at.as_deref().and_then(parse_utc_timestamp))
    {
        years.insert(local_date(ts, offset).year(), ());
    }
    years.into_keys().rev().collect()
}
