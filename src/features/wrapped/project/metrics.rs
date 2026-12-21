//! Metric aggregators for media-specific grain, cadence, eras, completions, and Janus flow metrics.

use super::{
    FULL_MONTHS, SHORT_MONTHS, format_local_date, format_short_local_date, local_date_for, parse_utc_timestamp,
};
use crate::database::entities::{
    consumption_event_type::ConsumptionEventType, consumption_events, media_type::MediaType,
};
use crate::features::wrapped::model::*;
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, Utc};
use std::collections::{BTreeMap, HashMap, HashSet};

const MIN_ERA_ITEMS: usize = 3;
const MIN_CYCLE_DAYS: i64 = 1;
const MIN_SKIP_HIGHLIGHT: usize = 2;

fn parent_identity(event: &consumption_events::Model, fallback_work_key: &str) -> String {
    if let Some(parent_id) = event.parent_id.as_deref().map(str::trim).filter(|value| !value.is_empty()) {
        return format!("id:{parent_id}");
    }
    if let Some(parent_title) = event.parent_title.as_deref().map(str::trim).filter(|value| !value.is_empty()) {
        return format!("title:{}", parent_title.to_ascii_lowercase());
    }
    format!("work:{fallback_work_key}")
}

pub(super) fn compute_grain(
    items: &[ConsumedEntry],
    active: &[(&consumption_events::Model, DateTime<Utc>, NaiveDate)],
) -> MediaGrainSummary {
    let by_event_id: HashMap<i64, &consumption_events::Model> =
        active.iter().map(|(event, _, _)| (event.id, *event)).collect();
    let mut shows = HashSet::new();
    let mut volumes = HashSet::new();
    let mut anime_series = HashSet::new();
    let mut manga_series = HashSet::new();
    let mut grain = MediaGrainSummary { total_items: items.len(), ..Default::default() };

    for entry in items {
        let parent_key = by_event_id
            .get(&entry.event_id)
            .map(|event| parent_identity(event, &entry.canonical_work_key))
            .unwrap_or_else(|| entry.canonical_work_key.clone());
        match entry.media_type {
            MediaType::Movie => grain.movies += 1,
            MediaType::Episode => {
                grain.episodes += 1;
                shows.insert(parent_key);
            }
            MediaType::Comic => {
                grain.comic_issues += 1;
                volumes.insert(parent_key);
            }
            MediaType::Book => grain.books += 1,
            MediaType::Game => grain.games += 1,
            MediaType::Anime => {
                grain.anime_episodes += 1;
                anime_series.insert(parent_key);
            }
            MediaType::Manga => {
                grain.manga_chapters += 1;
                manga_series.insert(parent_key);
            }
        }
        if let Some(minutes) = entry.runtime_minutes {
            grain.screen_runtime_minutes += minutes;
            grain.screen_runtime_items += 1;
        }
    }
    grain.distinct_shows = shows.len();
    grain.distinct_volumes = volumes.len();
    grain.distinct_anime = anime_series.len();
    grain.distinct_manga = manga_series.len();
    grain
}

pub(super) fn compute_top_mediums(items: &[ConsumedEntry], grain: &MediaGrainSummary) -> Vec<MediumBreakdown> {
    if items.is_empty() {
        return Vec::new();
    }
    let mut runtime_by_media: HashMap<MediaType, i64> = HashMap::new();
    for entry in items {
        if let Some(minutes) = entry.runtime_minutes {
            *runtime_by_media.entry(entry.media_type).or_default() += minutes;
        }
    }
    let candidates = [
        (MediaType::Movie, grain.movies, None),
        (MediaType::Episode, grain.episodes, Some(grain.distinct_shows)),
        (MediaType::Comic, grain.comic_issues, Some(grain.distinct_volumes)),
        (MediaType::Book, grain.books, None),
        (MediaType::Game, grain.games, None),
        (MediaType::Anime, grain.anime_episodes, Some(grain.distinct_anime)),
        (MediaType::Manga, grain.manga_chapters, Some(grain.distinct_manga)),
    ];
    let total = items.len() as f64;
    let mut mediums: Vec<MediumBreakdown> = candidates
        .into_iter()
        .filter(|(_, count, _)| *count > 0)
        .map(|(media_type, unit_count, distinct_parents)| {
            let grain_label = match (media_type, distinct_parents) {
                (MediaType::Movie, _) => pluralize(unit_count, "movie", "movies"),
                (MediaType::Episode, Some(shows)) => {
                    format!(
                        "{} across {}",
                        pluralize(unit_count, "episode", "episodes"),
                        pluralize(shows, "show", "shows")
                    )
                }
                (MediaType::Comic, Some(vols)) => {
                    format!(
                        "{} across {}",
                        pluralize(unit_count, "issue", "issues"),
                        pluralize(vols, "volume", "volumes")
                    )
                }
                (MediaType::Book, _) => pluralize(unit_count, "book", "books"),
                (MediaType::Game, _) => pluralize(unit_count, "game", "games"),
                (MediaType::Anime, Some(series)) => {
                    format!(
                        "{} across {}",
                        pluralize(unit_count, "episode", "episodes"),
                        pluralize(series, "series", "series")
                    )
                }
                (MediaType::Manga, Some(series)) => {
                    format!(
                        "{} across {}",
                        pluralize(unit_count, "chapter", "chapters"),
                        pluralize(series, "series", "series")
                    )
                }
                _ => pluralize(unit_count, "item", "items"),
            };
            let runtime_minutes = media_carries_screen_runtime(media_type)
                .then(|| runtime_by_media.get(&media_type).copied().filter(|&minutes| minutes > 0))
                .flatten();
            MediumBreakdown {
                media_type,
                label: media_display_label(media_type).to_owned(),
                unit_count,
                distinct_parents,
                grain_label,
                share_percent: ((unit_count as f64 / total) * 100.0).round() as u8,
                runtime_minutes,
            }
        })
        .collect();
    mediums.sort_by(|left, right| right.unit_count.cmp(&left.unit_count).then_with(|| left.label.cmp(&right.label)));
    mediums
}

pub(super) fn compute_monthly_cadence(items: &[ConsumedEntry]) -> (Vec<MonthlyPoint>, Option<MonthlyPoint>, usize) {
    let mut counts = [0_usize; 12];
    for entry in items {
        if let Some(slot) = entry.occurred_month.checked_sub(1).and_then(|idx| counts.get_mut(idx as usize)) {
            *slot += 1;
        }
    }
    let max_count = counts.iter().copied().max().unwrap_or(0);
    let active_months = counts.iter().filter(|&&count| count > 0).count();
    let peak_index = (max_count > 0).then(|| counts.iter().position(|&count| count == max_count)).flatten();
    let points: Vec<MonthlyPoint> = counts
        .into_iter()
        .enumerate()
        .map(|(index, count)| {
            let height_percent =
                if max_count == 0 { 0 } else { ((count as f64 / max_count as f64) * 100.0).round() as u8 };
            MonthlyPoint {
                month: (index + 1) as u8,
                short_label: SHORT_MONTHS[index].to_owned(),
                label: FULL_MONTHS[index].to_owned(),
                count,
                height_percent,
                is_peak: peak_index == Some(index),
            }
        })
        .collect();
    let peak = peak_index.and_then(|index| points.get(index).cloned());
    (points, peak, active_months)
}

pub(super) fn compute_eras(items: &[ConsumedEntry]) -> Option<EraHighlight> {
    let dated: Vec<(&ConsumedEntry, i32)> =
        items.iter().filter_map(|entry| entry.release_year.map(|year| (entry, year))).collect();
    if dated.len() < MIN_ERA_ITEMS {
        return None;
    }
    let mut counts: BTreeMap<i32, usize> = BTreeMap::new();
    for &(_, year) in &dated {
        let bucket_key = if year < 1970 { 1960 } else { (year / 10) * 10 };
        *counts.entry(bucket_key).or_default() += 1;
    }
    let total = dated.len() as f64;
    let buckets: Vec<EraBucket> = counts
        .into_iter()
        .map(|(key, count)| EraBucket {
            decade: if key < 1970 { "Pre-1970s".to_owned() } else { format!("{key}s") },
            count,
            share_percent: ((count as f64 / total) * 100.0).round() as u8,
        })
        .collect();
    let dominant = buckets
        .iter()
        .max_by(|left, right| left.count.cmp(&right.count).then_with(|| left.decade.cmp(&right.decade)))?;
    let (oldest_entry, oldest_year) =
        dated.iter().min_by(|(le, ly), (re, ry)| ly.cmp(ry).then_with(|| le.title.cmp(&re.title)))?;
    let (newest_entry, newest_year) =
        dated.iter().max_by(|(le, ly), (re, ry)| ly.cmp(ry).then_with(|| re.title.cmp(&le.title)))?;
    Some(EraHighlight {
        dominant_decade: dominant.decade.clone(),
        dated_items: dated.len(),
        buckets,
        oldest_title: oldest_entry.title.clone(),
        oldest_year: *oldest_year,
        newest_title: newest_entry.title.clone(),
        newest_year: *newest_year,
    })
}

pub(super) fn project_completed_watchlists(
    active: &[(&consumption_events::Model, DateTime<Utc>, NaiveDate)],
) -> Vec<CompletedWatchlistHighlight> {
    let mut by_watchlist: HashMap<i64, CompletedWatchlistHighlight> = HashMap::new();
    for &(event, _, local) in active {
        if event.event_type != ConsumptionEventType::WatchlistCompleted {
            continue;
        }
        by_watchlist.insert(
            event.watchlist_id,
            CompletedWatchlistHighlight {
                watchlist_id: event.watchlist_id,
                watchlist_name: event.watchlist_name.clone(),
                total_items: event.watchlist_total_items,
                completed_on: format_local_date(local),
                completed_month: local.month() as u8,
                occurred_at: event.occurred_at.clone().unwrap_or_default(),
            },
        );
    }
    let mut completed: Vec<_> = by_watchlist.into_values().collect();
    completed.sort_by(|left, right| {
        right.occurred_at.cmp(&left.occurred_at).then_with(|| left.watchlist_name.cmp(&right.watchlist_name))
    });
    completed
}

struct ShowAccumulator {
    parent_title: String,
    works: HashSet<String>,
    poster_path: Option<String>,
    last_date: NaiveDate,
    in_completed_list: bool,
}

pub(super) fn project_completed_shows(
    active: &[(&consumption_events::Model, DateTime<Utc>, NaiveDate)],
    completed_parents: &[CompletedParentRef],
    completed_watchlist_ids: &HashSet<i64>,
) -> Vec<CompletedShowHighlight> {
    let parent_totals: HashMap<(&str, MediaType), usize> = completed_parents
        .iter()
        .map(|entry| ((entry.parent_key.as_str(), entry.media_type), entry.total_items))
        .collect();
    let mut grouped: HashMap<(String, MediaType), ShowAccumulator> = HashMap::new();
    for &(event, _, local) in active {
        if event.event_type != ConsumptionEventType::ItemWatched {
            continue;
        }
        let Some(media_type) = event
            .media_type
            .filter(|kind| matches!(kind, MediaType::Episode | MediaType::Anime | MediaType::Comic | MediaType::Manga))
        else {
            continue;
        };
        let Some(parent_title) = event.parent_title.as_deref().map(str::trim).filter(|value| !value.is_empty()) else {
            continue;
        };
        let parent_key = event
            .parent_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| parent_title.to_ascii_lowercase());
        let work_key = event.canonical_work_key.clone().unwrap_or_else(|| format!("event:{}", event.id));
        let in_completed_list = completed_watchlist_ids.contains(&event.watchlist_id);
        let entry = grouped.entry((parent_key, media_type)).or_insert_with(|| ShowAccumulator {
            parent_title: parent_title.to_owned(),
            works: HashSet::new(),
            poster_path: event.poster_path.clone(),
            last_date: local,
            in_completed_list,
        });
        entry.works.insert(work_key);
        if entry.poster_path.is_none() && event.poster_path.is_some() {
            entry.poster_path.clone_from(&event.poster_path);
        }
        if local > entry.last_date {
            entry.last_date = local;
        }
        entry.in_completed_list |= in_completed_list;
    }
    let mut shows: Vec<CompletedShowHighlight> = grouped
        .into_iter()
        .filter_map(|((parent_key, media_type), acc)| {
            let total_items = parent_totals.get(&(parent_key.as_str(), media_type)).copied();
            if total_items.is_none() && !acc.in_completed_list {
                return None;
            }
            Some(CompletedShowHighlight {
                parent_key,
                parent_title: acc.parent_title,
                media_type,
                episodes_watched: acc.works.len(),
                total_items,
                completed_on: format_short_local_date(acc.last_date),
                poster_path: acc.poster_path,
            })
        })
        .collect();
    shows.sort_by(|left, right| {
        right.episodes_watched.cmp(&left.episodes_watched).then_with(|| left.parent_title.cmp(&right.parent_title))
    });
    shows
}

pub(super) fn count_yearly_intake(
    intake_works: &[IntakeWork],
    watched_event_intake: &[IntakeWork],
    year: i32,
    offset: FixedOffset,
) -> usize {
    let mut distinct: HashSet<&str> = HashSet::new();
    for work in intake_works.iter().chain(watched_event_intake.iter()) {
        if let Some(utc) = parse_utc_timestamp(&work.added_at)
            && local_date_for(utc, offset).year() == year
        {
            distinct.insert(work.canonical_work_key.as_str());
        }
    }
    distinct.len()
}

pub(super) fn compute_longest_cycle_time(
    items: &[ConsumedEntry],
    active: &[(&consumption_events::Model, DateTime<Utc>, NaiveDate)],
    offset: FixedOffset,
) -> Option<CycleTimeHighlight> {
    let by_event_id: HashMap<i64, (&consumption_events::Model, NaiveDate)> =
        active.iter().map(|&(event, _, local)| (event.id, (event, local))).collect();
    let (entry, cycle_days) = items
        .iter()
        .filter_map(|entry| Some((entry, entry.cycle_days.filter(|&days| days >= MIN_CYCLE_DAYS)?)))
        .max_by(|(le, ld), (re, rd)| {
            ld.cmp(rd).then_with(|| le.occurred_at.cmp(&re.occurred_at)).then_with(|| re.title.cmp(&le.title))
        })?;
    let added_on = by_event_id
        .get(&entry.event_id)
        .and_then(|(event, _)| event.item_added_at.as_deref())
        .and_then(parse_utc_timestamp)
        .map(|utc| format_short_local_date(local_date_for(utc, offset)))
        .unwrap_or_default();
    Some(CycleTimeHighlight {
        title: entry.title.clone(),
        parent_title: entry.parent_title.clone(),
        media_type: entry.media_type,
        watchlist_name: entry.watchlist_name.clone(),
        poster_path: entry.poster_path.clone(),
        added_on,
        watched_on: entry.occurred_date_label.clone(),
        cycle_days,
    })
}

pub(super) fn compute_rotation_highlights(
    active: &[(&consumption_events::Model, DateTime<Utc>, NaiveDate)],
    watched_watchlists: &HashSet<i64>,
    completed_watchlist_ids: &HashSet<i64>,
) -> Option<RotationHighlights> {
    let mut skip_counts: HashMap<i64, (String, usize)> = HashMap::new();
    let mut pause_counts: HashMap<i64, (String, usize)> = HashMap::new();
    let mut active_pause_start: HashMap<i64, (String, DateTime<Utc>)> = HashMap::new();
    let mut longest_pause: Option<PauseDurationHighlight> = None;
    let mut resumed_watchlists: Vec<(i64, String)> = Vec::new();
    let (mut total_skips, mut total_pauses, mut total_resumes) = (0_usize, 0_usize, 0_usize);

    for &(event, utc, _) in active {
        match event.event_type {
            ConsumptionEventType::WatchlistSkipped => {
                total_skips += 1;
                let entry = skip_counts.entry(event.watchlist_id).or_insert_with(|| (event.watchlist_name.clone(), 0));
                entry.0.clone_from(&event.watchlist_name);
                entry.1 += 1;
            }
            ConsumptionEventType::WatchlistPaused => {
                total_pauses += 1;
                let entry = pause_counts.entry(event.watchlist_id).or_insert_with(|| (event.watchlist_name.clone(), 0));
                entry.0.clone_from(&event.watchlist_name);
                entry.1 += 1;
                active_pause_start.insert(event.watchlist_id, (event.watchlist_name.clone(), utc));
            }
            ConsumptionEventType::WatchlistResumed => {
                total_resumes += 1;
                resumed_watchlists.push((event.watchlist_id, event.watchlist_name.clone()));
                if let Some((name, started_at)) = active_pause_start.remove(&event.watchlist_id)
                    && utc >= started_at
                {
                    let days = (utc - started_at).num_days();
                    if days >= 1 && longest_pause.as_ref().is_none_or(|best| days > best.days) {
                        longest_pause = Some(PauseDurationHighlight { watchlist_name: name, days });
                    }
                }
            }
            _ => {}
        }
    }

    let most_skipped = (total_skips >= MIN_SKIP_HIGHLIGHT)
        .then(|| {
            skip_counts.into_iter().max_by(|(_, (ln, lc)), (_, (rn, rc))| lc.cmp(rc).then_with(|| rn.cmp(ln))).map(
                |(watchlist_id, (watchlist_name, count))| WatchlistCountHighlight {
                    watchlist_id,
                    watchlist_name,
                    count,
                    eventually_completed: completed_watchlist_ids.contains(&watchlist_id),
                },
            )
        })
        .flatten();
    let most_paused = (total_pauses > 0)
        .then(|| {
            pause_counts.into_iter().max_by(|(_, (ln, lc)), (_, (rn, rc))| lc.cmp(rc).then_with(|| rn.cmp(ln))).map(
                |(watchlist_id, (watchlist_name, count))| WatchlistCountHighlight {
                    watchlist_id,
                    watchlist_name,
                    count,
                    eventually_completed: completed_watchlist_ids.contains(&watchlist_id),
                },
            )
        })
        .flatten();
    let comeback_watchlist = resumed_watchlists
        .into_iter()
        .find(|(id, _)| completed_watchlist_ids.contains(id) || watched_watchlists.contains(id))
        .map(|(_, name)| name);

    if most_skipped.is_none() && total_pauses == 0 && total_resumes == 0 {
        return None;
    }
    Some(RotationHighlights {
        total_skips,
        most_skipped,
        total_pauses,
        total_resumes,
        most_paused,
        longest_pause,
        comeback_watchlist,
    })
}
