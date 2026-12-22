//! Pure-Rust projection from append-only consumption events into a year-in-review report.

#[cfg(test)]
mod tests;

use super::model::*;
use crate::database::entities::{
    consumption_event_type::ConsumptionEventType as EventType, consumption_events::Model as Event,
    media_type::MediaType,
};
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, NaiveDateTime, Utc};
use std::collections::{BTreeMap, HashMap, HashSet};

type Active<'a> = (&'a Event, DateTime<Utc>, NaiveDate);
type ShowAcc = (String, HashSet<String>, NaiveDate, bool);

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

pub fn project_year(
    events: &[Event],
    intake_works: &[(String, String)],
    completed_parents: &HashSet<(String, MediaType)>,
    year: i32,
    offset: FixedOffset,
    origin: WrappedOrigin,
) -> WrappedReport {
    let compensated = compensated_ids(events);
    project_year_with_compensated(events, &compensated, intake_works, completed_parents, year, offset, origin)
}

pub(crate) fn project_year_with_compensated(
    events: &[Event],
    compensated: &HashSet<i64>,
    intake_works: &[(String, String)],
    completed_parents: &HashSet<(String, MediaType)>,
    year: i32,
    offset: FixedOffset,
    origin: WrappedOrigin,
) -> WrappedReport {
    let active: Vec<Active<'_>> = events
        .iter()
        .filter(|e| !compensated.contains(&e.id))
        .filter_map(|e| {
            let utc = e.occurred_at.as_deref().and_then(parse_utc_timestamp)?;
            let local = local_date(utc, offset);
            (local.year() == year).then_some((e, utc, local))
        })
        .collect();

    let mut done_lists = HashMap::new();
    for &(e, _, local) in active.iter().filter(|(e, _, _)| e.event_type == EventType::WatchlistCompleted) {
        let w = CompletedWatchlist {
            watchlist_id: e.watchlist_id,
            watchlist_name: e.watchlist_name.clone(),
            total_items: e.watchlist_total_items,
            completed_on: format_long_date(local),
            completed_month: local.month() as u8,
        };
        done_lists.insert(e.watchlist_id, (e.occurred_at.clone().unwrap_or_default(), w));
    }
    let completed_ids: HashSet<i64> = done_lists.keys().copied().collect();
    let mut done_vec: Vec<_> = done_lists.into_values().collect();
    done_vec.sort_by(|l, r| r.0.cmp(&l.0).then_with(|| l.1.watchlist_name.cmp(&r.1.watchlist_name)));
    let completed_watchlists: Vec<_> = done_vec.into_iter().map(|(_, w)| w).collect();

    let (mut seen, mut watched_lists, mut items) =
        (HashSet::with_capacity(active.len()), HashSet::new(), Vec::with_capacity(active.len()));
    let mut intake_keys: HashSet<String> = intake_works
        .iter()
        .filter(|(_, a)| parse_utc_timestamp(a).is_some_and(|ts| local_date(ts, offset).year() == year))
        .map(|(k, _)| k.clone())
        .collect();
    let mut grouped: HashMap<MediaType, (usize, HashSet<String>, i64)> = HashMap::new();
    let mut shows_acc: HashMap<(String, MediaType), ShowAcc> = HashMap::new();
    let (mut screen_runtime_minutes, mut monthly_counts, mut longest_cycle_time) =
        (0_i64, [0_usize; 12], None::<CycleTimeHighlight>);

    for &(e, utc, local) in &active {
        let (EventType::ItemWatched, Some(media)) = (e.event_type, e.media_type) else { continue };
        let key = e.canonical_work_key.clone().unwrap_or_else(|| format!("event:{}", e.id));
        let added_utc = e.item_added_at.as_deref().and_then(parse_utc_timestamp);
        if added_utc.is_some_and(|ts| local_date(ts, offset).year() == year) {
            intake_keys.insert(key.clone());
        }
        watched_lists.insert(e.watchlist_id);
        let pkey =
            media_has_parents(media).then(|| parent_key(e.parent_id.as_deref(), e.parent_title.as_deref())).flatten();
        if let (Some(pk), Some(pt)) =
            (pkey.as_ref(), e.parent_title.as_deref().map(str::trim).filter(|v| !v.is_empty()))
        {
            let done = completed_ids.contains(&e.watchlist_id);
            let acc =
                shows_acc.entry((pk.clone(), media)).or_insert_with(|| (pt.to_owned(), HashSet::new(), local, done));
            acc.1.insert(key.clone());
            (acc.2, acc.3) = (acc.2.max(local), acc.3 | done);
        }
        if !seen.insert(key.clone()) {
            continue;
        }
        let runtime_minutes = media_carries_screen_runtime(media).then(|| e.runtime.filter(|&m| m > 0)).flatten();
        let stat = grouped.entry(media).or_default();
        stat.0 += 1;
        if media_has_parents(media) {
            stat.1.insert(pkey.unwrap_or_else(|| key.clone()));
        }
        if let Some(m) = runtime_minutes {
            stat.2 += m;
            screen_runtime_minutes += m;
        }
        monthly_counts[(local.month() - 1) as usize] += 1;
        let ep = e.episode.as_deref().map(str::trim).unwrap_or("");
        let sequence_label = match media {
            _ if ep.is_empty() || media == MediaType::Movie => String::new(),
            MediaType::Comic => format!("Issue #{ep}"),
            MediaType::Manga => format!("Ch. {ep}"),
            MediaType::Episode | MediaType::Anime => {
                e.season.map_or_else(|| format!("Ep. {ep}"), |s| format!("S{s} E{ep}"))
            }
            _ => String::new(),
        };
        let release_year = e
            .release_date
            .as_deref()
            .and_then(|r| r.trim().split('-').next())
            .filter(|p| p.len() == 4)
            .and_then(|p| p.parse::<i32>().ok())
            .filter(|&y| (1880..=2100).contains(&y));
        let cycle_days = added_utc.filter(|a| utc >= *a).map(|a| (utc - a).num_days());
        let entry = ConsumedEntry {
            canonical_work_key: key,
            media_type: media,
            title: e.title.clone().unwrap_or_else(|| "Untitled".into()),
            parent_title: e.parent_title.clone().filter(|v| !v.trim().is_empty()),
            sequence_label,
            watchlist_id: e.watchlist_id,
            watchlist_name: e.watchlist_name.clone(),
            poster_path: e.poster_path.clone().filter(|v| !v.trim().is_empty()),
            release_year,
            runtime_minutes,
            occurred_at: e.occurred_at.clone().unwrap_or_default(),
            occurred_date_label: format_short_date(local),
            occurred_month: local.month() as u8,
            cycle_days,
        };
        if let (Some(days), Some(added_ts)) = (cycle_days.filter(|&d| d >= 1), added_utc)
            && longest_cycle_time.as_ref().is_none_or(|b| {
                days.cmp(&b.cycle_days)
                    .then_with(|| entry.occurred_at.cmp(&b.item.occurred_at))
                    .then_with(|| b.item.title.cmp(&entry.title))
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
    items.sort_by(|l, r| {
        r.occurred_at.cmp(&l.occurred_at).then_with(|| r.canonical_work_key.cmp(&l.canonical_work_key))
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
    mediums.sort_by(|l, r| {
        r.units.cmp(&l.units).then_with(|| media_display_label(l.media_type).cmp(media_display_label(r.media_type)))
    });
    let mut completed_shows: Vec<_> = shows_acc
        .into_iter()
        .filter_map(|((k, media_type), (parent_title, works, last, done))| {
            (done || completed_parents.contains(&(k, media_type))).then(|| CompletedShow {
                parent_title,
                media_type,
                episodes_watched: works.len(),
                completed_on: format_short_date(last),
            })
        })
        .collect();
    completed_shows.sort_by(|l, r| {
        r.episodes_watched
            .cmp(&l.episodes_watched)
            .then_with(|| l.parent_title.cmp(&r.parent_title))
            .then_with(|| l.media_type.as_str().cmp(r.media_type.as_str()))
    });

    let (total_items, intake_count, eras) = (items.len(), intake_keys.len(), compute_eras(&items));
    let flow = FlowMetrics {
        intake_count,
        throughput_count: total_items,
        net_backlog_delta: intake_count as i64 - total_items as i64,
        longest_cycle_time,
        rotation: compute_rotation(&active, &watched_lists, &completed_ids),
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
    .filter_map(|(keep, c)| keep.then_some(c))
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

fn compute_eras(items: &[ConsumedEntry]) -> Option<EraHighlight> {
    let dated: Vec<_> = items.iter().filter_map(|e| Some((e, e.release_year?))).collect();
    if dated.len() < 3 {
        return None;
    }
    let mut counts: BTreeMap<i32, usize> = BTreeMap::new();
    for &(_, y) in &dated {
        *counts.entry(if y < 1970 { 1960 } else { (y / 10) * 10 }).or_default() += 1;
    }
    let buckets: Vec<_> =
        counts.into_iter().map(|(k, c)| (if k < 1970 { "Pre-1970s".into() } else { format!("{k}s") }, c)).collect();
    let dominant_decade = buckets.iter().max_by(|l, r| l.1.cmp(&r.1).then_with(|| l.0.cmp(&r.0)))?.0.clone();
    let (old, oy) = dated.iter().min_by(|(le, ly), (re, ry)| ly.cmp(ry).then_with(|| le.title.cmp(&re.title)))?;
    let (new, ny) = dated.iter().max_by(|(le, ly), (re, ry)| ly.cmp(ry).then_with(|| re.title.cmp(&le.title)))?;
    Some(EraHighlight {
        dominant_decade,
        dated_items: dated.len(),
        buckets,
        oldest: (old.title.clone(), *oy),
        newest: (new.title.clone(), *ny),
    })
}

fn bump_count(map: &mut HashMap<i64, (String, usize)>, e: &Event) {
    let entry = map.entry(e.watchlist_id).or_insert_with(|| (e.watchlist_name.clone(), 0));
    entry.0.clone_from(&e.watchlist_name);
    entry.1 += 1;
}

fn compute_rotation(
    active: &[Active<'_>],
    watched: &HashSet<i64>,
    completed: &HashSet<i64>,
) -> Option<RotationHighlights> {
    let (mut skips, mut pauses, mut pause_start, mut resumed) =
        (HashMap::new(), HashMap::new(), HashMap::new(), Vec::new());
    let (mut total_skips, mut total_pauses, mut total_resumes, mut longest_pause) = (0, 0, 0, None::<(String, i64)>);
    for &(e, utc, _) in active {
        match e.event_type {
            EventType::WatchlistSkipped => {
                total_skips += 1;
                bump_count(&mut skips, e);
            }
            EventType::WatchlistPaused => {
                total_pauses += 1;
                bump_count(&mut pauses, e);
                pause_start.insert(e.watchlist_id, (e.watchlist_name.clone(), utc));
            }
            EventType::WatchlistResumed => {
                total_resumes += 1;
                resumed.push((e.watchlist_id, e.watchlist_name.clone()));
                if let Some((name, start)) = pause_start.remove(&e.watchlist_id) {
                    let d = (utc - start).num_days();
                    if d >= 1 && longest_pause.as_ref().is_none_or(|(_, best)| d > *best) {
                        longest_pause = Some((name, d));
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
