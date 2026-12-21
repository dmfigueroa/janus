//! HTTP handlers, content negotiation, and Askama presentation for `/wrapped/{year}`.

use super::model::*;
use super::storage::{
    LoadedWrapped, current_local_year, freeze_wrapped_year, load_available_years, load_wrapped_year,
    local_timezone_offset,
};
use crate::database::entities::media_type::MediaType;
use crate::features::PrimaryNav;
use crate::features::watchlists::{
    Watchlists,
    format::{format_count, format_timestamp_date},
    poster_url,
};
use crate::http::{
    Representation, ResponseFormat, WebClient, json_error, json_response, render_api_template, see_other_owned,
    vary_response,
};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::Response,
};
use chrono::FixedOffset;
use serde::Deserialize;
use serde_json::json;

const POSTER_BASE: &str = "https://image.tmdb.org/t/p/w200/";

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct WrappedQuery {
    medium: String,
    month: String,
    q: String,
    tz: Option<i32>,
}

impl WrappedQuery {
    fn offset(&self) -> FixedOffset {
        self.tz
            .filter(|&minutes| (-720..=840).contains(&minutes))
            .and_then(|minutes| FixedOffset::east_opt(minutes * 60))
            .unwrap_or_else(local_timezone_offset)
    }

    fn filter(&self) -> BreakdownFilter {
        let medium = MediaType::parse(self.medium.trim());
        let month = self.month.trim().parse::<u8>().ok().filter(|&month| (1..=12).contains(&month));
        BreakdownFilter { medium, month, query: self.q.trim().to_owned() }
    }
}

pub async fn index(
    State(lists): State<Watchlists>,
    Query(query): Query<WrappedQuery>,
    format: ResponseFormat,
) -> Response {
    let offset = query.offset();
    let current_year = current_local_year(offset);
    if format.representation() == Representation::Json {
        return match load_available_years(&lists.0, offset).await {
            Ok(years) => json_response(StatusCode::OK, json!({ "currentYear": current_year, "years": years })),
            Err(error) => {
                eprintln!("Wrapped index load failed: {error}");
                json_error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "Unable to load wrapped years.")
            }
        };
    }
    let location = match query.tz {
        Some(tz) => format!("/wrapped/{current_year}?tz={tz}"),
        None => format!("/wrapped/{current_year}"),
    };
    see_other_owned(location)
}

pub async fn year_page(
    State(lists): State<Watchlists>,
    Path(raw_year): Path<String>,
    Query(query): Query<WrappedQuery>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let Some(year) = parse_year(&raw_year) else {
        let client = WebClient::from(&headers, format);
        return if client.is_json() {
            json_error(StatusCode::BAD_REQUEST, "invalid_year", "Year must be a 4-digit number between 1970 and 9999.")
        } else {
            vary_response(format, (StatusCode::BAD_REQUEST, "Invalid year.").into_response_plain())
        };
    };
    let offset = query.offset();
    let loaded = match load_wrapped_year(&lists.0, year, offset).await {
        Ok(loaded) => loaded,
        Err(error) => {
            eprintln!("Wrapped load failed for {year}: {error}");
            let client = WebClient::from(&headers, format);
            return if client.is_json() {
                json_error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "Unable to load year in review.")
            } else {
                vary_response(
                    format,
                    (StatusCode::INTERNAL_SERVER_ERROR, "Unable to load year in review.").into_response_plain(),
                )
            };
        }
    };
    let filter = query.filter();
    let client = WebClient::from(&headers, format);
    if client.is_json() {
        let filtered_items = filter.filter_items(&loaded.report.items);
        let filtered_watchlists = filter.filter_completed_watchlists(&loaded.report.completed_watchlists);
        return json_response(
            StatusCode::OK,
            json!({
                "report": loaded.report,
                "availableYears": loaded.available_years,
                "canFreeze": loaded.can_freeze,
                "filteredItems": filtered_items,
                "filteredCompletedWatchlists": filtered_watchlists,
            }),
        );
    }
    let view = WrappedView::build(loaded, &filter, query.tz);
    if client.htmx {
        return render_api_template(
            StatusCode::OK,
            BreakdownFragment { view: &view },
            "Unable to render wrapped breakdown.",
        );
    }
    vary_response(
        format,
        crate::http::render_template(
            StatusCode::OK,
            &WrappedPage { view: &view, nav: PrimaryNav::none() },
            "Unable to render year in review.",
        ),
    )
}

pub async fn freeze_year(
    State(lists): State<Watchlists>,
    Path(raw_year): Path<String>,
    Query(query): Query<WrappedQuery>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let client = WebClient::from(&headers, format);
    let Some(year) = parse_year(&raw_year) else {
        return if client.is_json() {
            json_error(StatusCode::BAD_REQUEST, "invalid_year", "Year must be a 4-digit number between 1970 and 9999.")
        } else {
            vary_response(format, (StatusCode::BAD_REQUEST, "Invalid year.").into_response_plain())
        };
    };
    let offset = query.offset();
    match freeze_wrapped_year(&lists.0, year, offset).await {
        Ok(report) if client.is_json() => {
            json_response(StatusCode::OK, json!({ "success": true, "code": "frozen", "report": report }))
        }
        Ok(_) => {
            let location = match query.tz {
                Some(tz) => format!("/wrapped/{year}?tz={tz}"),
                None => format!("/wrapped/{year}"),
            };
            see_other_owned(location)
        }
        Err(error) => {
            eprintln!("Wrapped freeze failed for {year}: {error}");
            if client.is_json() {
                json_error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "Unable to freeze snapshot.")
            } else {
                vary_response(
                    format,
                    (StatusCode::INTERNAL_SERVER_ERROR, "Unable to freeze snapshot.").into_response_plain(),
                )
            }
        }
    }
}

trait PlainResponse {
    fn into_response_plain(self) -> Response;
}

impl PlainResponse for (StatusCode, &'static str) {
    fn into_response_plain(self) -> Response {
        axum::response::IntoResponse::into_response(self)
    }
}

fn parse_year(raw: &str) -> Option<i32> {
    (raw.len() == 4 && raw.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| raw.parse::<i32>().ok().filter(|&year| (1970..=9999).contains(&year)))
        .flatten()
}

pub(crate) struct MediumFilterOption {
    pub(crate) label: String,
    pub(crate) count_label: String,
    pub(crate) href: String,
    pub(crate) active: bool,
}

pub(crate) struct MonthFilterOption {
    pub(crate) value: u8,
    pub(crate) label: String,
    pub(crate) count: usize,
    pub(crate) selected: bool,
}

pub(crate) struct ConsumedRowView {
    pub(crate) title: String,
    pub(crate) parent_title: String,
    pub(crate) sequence_label: String,
    pub(crate) media_label: &'static str,
    pub(crate) media_key: &'static str,
    pub(crate) watchlist_id: i64,
    pub(crate) watchlist_name: String,
    pub(crate) poster: String,
    pub(crate) release_year: String,
    pub(crate) runtime_label: String,
    pub(crate) occurred_date_label: String,
    pub(crate) cycle_label: String,
}

pub(crate) struct CycleHighlightView {
    pub(crate) title: String,
    pub(crate) parent_title: String,
    pub(crate) media_label: &'static str,
    pub(crate) watchlist_name: String,
    pub(crate) poster: String,
    pub(crate) added_on: String,
    pub(crate) watched_on: String,
    pub(crate) cycle_days_label: String,
}

pub(crate) struct WrappedView {
    pub(crate) year: i32,
    pub(crate) available_years: Vec<i32>,
    pub(crate) can_freeze: bool,
    pub(crate) is_frozen: bool,
    pub(crate) origin_label: String,
    pub(crate) report: WrappedReport,
    pub(crate) total_items_label: String,
    pub(crate) grain_pills: Vec<String>,
    pub(crate) screen_runtime_label: String,
    pub(crate) screen_runtime_days: String,
    pub(crate) intake_label: String,
    pub(crate) throughput_label: String,
    pub(crate) delta_signed: String,
    pub(crate) delta_verdict: &'static str,
    pub(crate) delta_tone: &'static str,
    pub(crate) cycle_highlight: Option<CycleHighlightView>,
    pub(crate) medium_filters: Vec<MediumFilterOption>,
    pub(crate) month_options: Vec<MonthFilterOption>,
    pub(crate) active_medium: String,
    pub(crate) query: String,
    pub(crate) filter_active: bool,
    pub(crate) clear_href: String,
    pub(crate) tz_suffix: String,
    pub(crate) tz_param: Option<i32>,
    pub(crate) filtered_items: Vec<ConsumedRowView>,
    pub(crate) filtered_completed_watchlists: Vec<CompletedWatchlistHighlight>,
}

impl WrappedView {
    fn build(loaded: LoadedWrapped, filter: &BreakdownFilter, tz: Option<i32>) -> Self {
        let report = loaded.report;
        let year = report.year;
        let is_frozen = report.origin.is_frozen();
        let origin_label = match &report.origin {
            WrappedOrigin::Live => "Live".to_owned(),
            WrappedOrigin::Frozen { frozen_at } => format_timestamp_date(frozen_at)
                .map_or_else(|| "Frozen snapshot".to_owned(), |date| format!("Frozen {date}")),
        };
        let tz_suffix = tz.map_or_else(String::new, |minutes| format!("?tz={minutes}"));
        let filter_href = |medium: Option<&str>| {
            let mut serializer = form_urlencoded::Serializer::new(String::new());
            if let Some(medium) = medium {
                serializer.append_pair("medium", medium);
            }
            if let Some(month) = filter.month {
                serializer.append_pair("month", &month.to_string());
            }
            if !filter.query.is_empty() {
                serializer.append_pair("q", &filter.query);
            }
            if let Some(minutes) = tz {
                serializer.append_pair("tz", &minutes.to_string());
            }
            let encoded = serializer.finish();
            if encoded.is_empty() { format!("/wrapped/{year}") } else { format!("/wrapped/{year}?{encoded}") }
        };

        let mut medium_filters = vec![MediumFilterOption {
            label: "All".to_owned(),
            count_label: format_count(report.grain.total_items),
            href: filter_href(None),
            active: filter.medium.is_none(),
        }];
        for medium in &report.top_mediums {
            medium_filters.push(MediumFilterOption {
                label: medium.label.clone(),
                count_label: format_count(medium.unit_count),
                href: filter_href(Some(medium.media_type.as_str())),
                active: filter.medium == Some(medium.media_type),
            });
        }

        let month_options: Vec<MonthFilterOption> = report
            .monthly_cadence
            .iter()
            .filter(|point| point.count > 0)
            .map(|point| MonthFilterOption {
                value: point.month,
                label: point.label.clone(),
                count: point.count,
                selected: filter.month == Some(point.month),
            })
            .collect();

        let filtered_items: Vec<ConsumedRowView> = filter
            .filter_items(&report.items)
            .into_iter()
            .map(|entry| ConsumedRowView {
                title: entry.title.clone(),
                parent_title: entry.parent_title.clone().unwrap_or_default(),
                sequence_label: entry.sequence_label.clone(),
                media_label: entry.media_label(),
                media_key: entry.media_type.as_str(),
                watchlist_id: entry.watchlist_id,
                watchlist_name: entry.watchlist_name.clone(),
                poster: entry.poster_path.as_deref().map_or_else(String::new, |path| poster_url(path, POSTER_BASE)),
                release_year: entry.release_year.map_or_else(String::new, |y| y.to_string()),
                runtime_label: entry.runtime_label(),
                occurred_date_label: entry.occurred_date_label.clone(),
                cycle_label: entry
                    .cycle_days
                    .filter(|&days| days >= 1)
                    .map_or_else(String::new, |days| format!("Waited {}d", format_count(days))),
            })
            .collect();

        let filtered_completed_watchlists: Vec<CompletedWatchlistHighlight> =
            filter.filter_completed_watchlists(&report.completed_watchlists).into_iter().cloned().collect();

        let cycle_highlight = report.flow.longest_cycle_time.as_ref().map(|cycle| CycleHighlightView {
            title: cycle.title.clone(),
            parent_title: cycle.parent_title.clone().unwrap_or_default(),
            media_label: media_display_label(cycle.media_type),
            watchlist_name: cycle.watchlist_name.clone(),
            poster: cycle.poster_path.as_deref().map_or_else(String::new, |path| poster_url(path, POSTER_BASE)),
            added_on: cycle.added_on.clone(),
            watched_on: cycle.watched_on.clone(),
            cycle_days_label: pluralize(cycle.cycle_days as usize, "day", "days"),
        });

        let delta_tone = match report.flow.net_backlog_delta.cmp(&0) {
            std::cmp::Ordering::Less => "shrunk",
            std::cmp::Ordering::Greater => "grew",
            std::cmp::Ordering::Equal => "steady",
        };

        let clear_href = format!("/wrapped/{year}{tz_suffix}");
        Self {
            year,
            available_years: loaded.available_years,
            can_freeze: loaded.can_freeze,
            is_frozen,
            origin_label,
            total_items_label: format_count(report.grain.total_items),
            grain_pills: report.grain.grain_pills(),
            screen_runtime_label: report.grain.screen_runtime_label(),
            screen_runtime_days: report.grain.screen_runtime_days().unwrap_or_default(),
            intake_label: format_count(report.flow.intake_count),
            throughput_label: format_count(report.flow.throughput_count),
            delta_signed: report.flow.delta_signed(),
            delta_verdict: report.flow.delta_verdict(),
            delta_tone,
            cycle_highlight,
            medium_filters,
            month_options,
            active_medium: filter.medium.map_or_else(String::new, |kind| kind.as_str().to_owned()),
            query: filter.query.clone(),
            filter_active: filter.is_active(),
            clear_href,
            tz_suffix,
            tz_param: tz,
            filtered_items,
            filtered_completed_watchlists,
            report,
        }
    }

    pub(crate) fn has_activity(&self) -> bool {
        !self.report.deck_cards.is_empty() || !self.report.items.is_empty()
    }

    pub(crate) fn show_completed_shows(&self) -> bool {
        !self.report.completed_shows.is_empty()
            && matches!(self.active_medium.as_str(), "" | "episode" | "anime" | "comic" | "manga")
    }

    pub(crate) fn card_slug(&self, card: &HighlightDeckCard) -> &'static str {
        match card {
            HighlightDeckCard::YearOverview => "overview",
            HighlightDeckCard::MediumsAndRuntime => "mediums",
            HighlightDeckCard::MonthlyCadence => "cadence",
            HighlightDeckCard::ErasByReleaseDate => "eras",
            HighlightDeckCard::CompletedMilestones => "completed",
            HighlightDeckCard::QueueFlow => "flow",
            HighlightDeckCard::LongestCycleTime => "cycle",
            HighlightDeckCard::RotationPulse => "rotation",
        }
    }

    pub(crate) fn year_href(&self, target_year: &i32) -> String {
        format!("/wrapped/{target_year}{}", self.tz_suffix)
    }

    pub(crate) fn freeze_href(&self) -> String {
        format!("/wrapped/{}/freeze{}", self.year, self.tz_suffix)
    }
}

crate::http::tpl!(WrappedPage<'a>, "wrapped.html", view: &'a WrappedView, nav: PrimaryNav);
crate::http::tpl!(BreakdownFragment<'a>, "wrapped-breakdown.html", view: &'a WrappedView);
