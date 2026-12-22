//! HTTP handlers, content negotiation, and Askama presentation for `/wrapped/{year}`.

use super::cache::{CachedWrapped, WrappedCache};
use super::model::*;
use super::storage::{
    current_local_year, current_seasonal_review_year, freeze_wrapped_year, load_available_years,
    load_wrapped_cache_version, local_timezone_offset,
};
use crate::database::entities::media_type::MediaType;
use crate::features::{
    PrimaryNav,
    watchlists::{
        Watchlists,
        format::{format_count, format_runtime},
    },
};
use crate::http::{
    API_VARY, Representation, ResponseFormat, WebClient, if_none_match_matches, json_error, json_response,
    not_modified_with_vary, render_api_template, render_template, see_other_owned, vary_response, with_html_etag,
};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::FixedOffset;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct WrappedQuery {
    medium: String,
    month: String,
    q: String,
    tz: Option<i32>,
    page: Option<usize>,
    append: Option<String>,
}

impl WrappedQuery {
    fn is_append(&self) -> bool {
        matches!(self.append.as_deref(), Some("1" | "true"))
    }
    fn offset(&self) -> FixedOffset {
        self.tz
            .filter(|&minutes| (-720..=840).contains(&minutes))
            .and_then(|minutes| FixedOffset::east_opt(minutes * 60))
            .unwrap_or_else(local_timezone_offset)
    }
    fn year_url(&self, year: i32) -> String {
        self.tz.map_or_else(|| format!("/wrapped/{year}"), |tz| format!("/wrapped/{year}?tz={tz}"))
    }
    fn compute_etag(
        &self,
        cache_version: i64,
        year: i32,
        offset: FixedOffset,
        filter: &BreakdownFilter,
        is_htmx: bool,
    ) -> String {
        let mut hasher = Sha256::new();
        hasher.update(
            format!(
                "{}|v{cache_version}|y{year}|o{}|c{}|m{:?}|mo{:?}|q{}|p{}|a{}|h{is_htmx}|t{:?}",
                crate::RENDER_VERSION,
                offset.local_minus_utc(),
                current_local_year(offset),
                filter.medium.map(MediaType::as_str),
                filter.month,
                filter.query,
                self.page.unwrap_or(1),
                self.is_append(),
                self.tz,
            )
            .as_bytes(),
        );
        format!("\"{:x}\"", hasher.finalize())
    }
}

fn fail(client: WebClient, status: StatusCode, code: &'static str, message: &'static str) -> Response {
    if client.is_json() {
        json_error(status, code, message)
    } else {
        vary_response(client.format, (status, message).into_response())
    }
}

fn parse_year(raw: &str, client: WebClient) -> Result<i32, Response> {
    (raw.len() == 4 && raw.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| raw.parse::<i32>().ok().filter(|&year| (1970..=9999).contains(&year)))
        .flatten()
        .ok_or_else(|| fail(client, StatusCode::BAD_REQUEST, "invalid_year", "Year must be between 1970 and 9999."))
}

pub async fn index(
    State(lists): State<Watchlists>,
    Query(query): Query<WrappedQuery>,
    format: ResponseFormat,
) -> Response {
    let offset = query.offset();
    let current_year = current_seasonal_review_year(offset).unwrap_or_else(|| current_local_year(offset));
    if format.representation() != Representation::Json {
        return see_other_owned(query.year_url(current_year));
    }
    match load_available_years(&lists.0, offset).await {
        Ok(years) => json_response(StatusCode::OK, json!({ "currentYear": current_year, "years": years })),
        Err(error) => {
            eprintln!("Janus End index failed: {error}");
            json_error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "Unable to load Janus End years.")
        }
    }
}

pub async fn year_page(
    State(lists): State<Watchlists>,
    State(cache): State<WrappedCache>,
    Path(raw_year): Path<String>,
    Query(query): Query<WrappedQuery>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let client = WebClient::from(&headers, format);
    let year = match parse_year(&raw_year, client) {
        Ok(year) => year,
        Err(response) => return response,
    };
    let offset = query.offset();
    let filter = BreakdownFilter {
        medium: MediaType::parse(query.medium.trim()),
        month: query.month.trim().parse::<u8>().ok().filter(|&month| (1..=12).contains(&month)),
        query: query.q.trim().to_owned(),
    };
    let page = query.page.unwrap_or(1);

    if !client.is_json()
        && let Some(if_none_match) = headers.get(header::IF_NONE_MATCH)
        && let Ok(cache_version) = load_wrapped_cache_version(&lists.0).await
    {
        let etag = query.compute_etag(cache_version, year, offset, &filter, client.htmx);
        if if_none_match_matches(Some(if_none_match), &etag) {
            return not_modified_with_vary(&etag, if client.htmx { API_VARY } else { format.vary() });
        }
    }

    let (cache_version, cached) = match cache.load_year(&lists.0, year, offset).await {
        Ok(loaded) => loaded,
        Err(error) => {
            eprintln!("Wrapped load failed for {year}: {error}");
            return fail(client, StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "Unable to load year in review.");
        }
    };

    if client.is_json() {
        let matched_indices = cached.matching_item_indices(&filter);
        let (page_indices, pagination) = WallPagination::paginate(&matched_indices, page, POSTER_WALL_PAGE_SIZE);
        let page_items: Vec<_> =
            page_indices.iter().map(|&item_index| &cached.loaded.report.items[item_index]).collect();
        return json_response(
            StatusCode::OK,
            json!({
                "report": &cached.loaded.report,
                "availableYears": &cached.loaded.available_years,
                "canFreeze": cached.loaded.can_freeze,
                "filteredItems": page_items,
                "pagination": pagination,
                "filteredCompletedWatchlists": filter.filter_completed_watchlists(&cached.loaded.report.completed_watchlists),
            }),
        );
    }

    let etag = query.compute_etag(cache_version, year, offset, &filter, client.htmx);
    let view = WrappedView::from_cached(&cached, filter, page, query.tz, client.htmx && query.is_append());
    let response = if client.htmx && query.is_append() {
        render_api_template(StatusCode::OK, WallChunkFragment { view: &view }, "Unable to render items.")
    } else if client.htmx {
        render_api_template(StatusCode::OK, BreakdownFragment { view: &view }, "Unable to render breakdown.")
    } else {
        vary_response(
            format,
            render_template(StatusCode::OK, &WrappedPage { view: &view, nav: PrimaryNav::none() }, "Unable to render."),
        )
    };
    with_html_etag(response, &etag)
}

pub async fn freeze_year(
    State(lists): State<Watchlists>,
    Path(raw_year): Path<String>,
    Query(query): Query<WrappedQuery>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let client = WebClient::from(&headers, format);
    let year = match parse_year(&raw_year, client) {
        Ok(year) => year,
        Err(response) => return response,
    };
    match freeze_wrapped_year(&lists.0, year, query.offset()).await {
        Ok(report) if client.is_json() => {
            json_response(StatusCode::OK, json!({ "success": true, "code": "frozen", "report": report }))
        }
        Ok(_) => see_other_owned(query.year_url(year)),
        Err(error) => {
            eprintln!("Wrapped freeze failed for {year}: {error}");
            fail(client, StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "Unable to freeze snapshot.")
        }
    }
}

pub(crate) struct PosterWallEntry<'a> {
    pub(crate) item: &'a ConsumedEntry,
    pub(crate) poster_url: &'a str,
}

pub(crate) struct WrappedView<'a> {
    pub(crate) cached: &'a CachedWrapped,
    pub(crate) available_years: &'a [i32],
    pub(crate) can_freeze: bool,
    pub(crate) origin_label: &'a str,
    pub(crate) report: &'a WrappedReport,
    pub(crate) filter: BreakdownFilter,
    pub(crate) tz_param: Option<i32>,
    pub(crate) wall_entries: Vec<PosterWallEntry<'a>>,
    pub(crate) wall_pagination: WallPagination,
    pub(crate) completed_watchlists: Vec<&'a CompletedWatchlist>,
    pub(crate) completed_shows: Vec<&'a CompletedShow>,
}

impl<'a> WrappedView<'a> {
    fn from_cached(
        cached: &'a CachedWrapped,
        filter: BreakdownFilter,
        page: usize,
        timezone_param: Option<i32>,
        append_only: bool,
    ) -> Self {
        let report = &cached.loaded.report;
        let matched_indices = cached.matching_item_indices(&filter);
        let (page_indices, wall_pagination) = WallPagination::paginate(&matched_indices, page, POSTER_WALL_PAGE_SIZE);
        let wall_entries = page_indices
            .iter()
            .map(|&item_index| PosterWallEntry {
                item: &report.items[item_index],
                poster_url: &cached.poster_urls[item_index],
            })
            .collect();
        let (completed_watchlists, completed_shows) = if append_only {
            (Vec::new(), Vec::new())
        } else {
            (
                filter.filter_completed_watchlists(&report.completed_watchlists),
                filter.filter_completed_shows(&report.completed_shows),
            )
        };
        Self {
            cached,
            available_years: &cached.loaded.available_years,
            can_freeze: cached.loaded.can_freeze,
            origin_label: &cached.origin_label,
            report,
            filter,
            tz_param: timezone_param,
            wall_entries,
            wall_pagination,
            completed_watchlists,
            completed_shows,
        }
    }

    pub(crate) fn hero_posters(&self) -> &[(String, String)] {
        &self.cached.hero_posters
    }
    pub(crate) fn slide_poster(&self, idx: impl std::borrow::Borrow<usize>) -> &str {
        let posters = &self.cached.hero_posters;
        if posters.is_empty() { "" } else { posters[*idx.borrow() % posters.len()].1.as_str() }
    }
    pub(crate) fn verb(&self) -> &'static str {
        if self.report.mediums.iter().all(|m| media_carries_screen_runtime(m.media_type)) {
            "watched"
        } else {
            "finished"
        }
    }
    pub(crate) fn plural(&self, n: impl std::borrow::Borrow<usize>, singular: &str, plural: &str) -> String {
        let n = *n.borrow();
        format!("{} {}", format_count(n), if n == 1 { singular } else { plural })
    }
    pub(crate) fn flow_bar(&self, v: &usize) -> u8 {
        pct(*v, self.report.flow.intake_count.max(self.report.flow.throughput_count))
    }
    pub(crate) fn screen_days(&self) -> String {
        if self.report.screen_runtime_minutes >= 1440 {
            format!("· {:.1} days", self.report.screen_runtime_minutes as f64 / 1440.0)
        } else {
            String::new()
        }
    }
    pub(crate) fn href(&self, year: &i32, suffix: &str) -> String {
        self.tz_param.map_or_else(|| format!("/wrapped/{year}{suffix}"), |m| format!("/wrapped/{year}{suffix}?tz={m}"))
    }
    fn breakdown_href(&self, medium: Option<&MediaType>, page: Option<usize>, append: bool) -> String {
        let mut s = form_urlencoded::Serializer::new(String::new());
        let (month, tz, page_str) = (
            self.filter.month.map(|m| m.to_string()),
            self.tz_param.map(|m| m.to_string()),
            page.filter(|&p| p > 1).map(|p| p.to_string()),
        );
        for (k, v) in [
            ("medium", medium.copied().map(MediaType::as_str)),
            ("month", month.as_deref()),
            ("q", (!self.filter.query.is_empty()).then_some(self.filter.query.as_str())),
            ("tz", tz.as_deref()),
            ("page", page_str.as_deref()),
            ("append", append.then_some("1")),
        ] {
            if let Some(v) = v {
                s.append_pair(k, v);
            }
        }
        let q = s.finish();
        if q.is_empty() {
            format!("/wrapped/{}", self.report.year)
        } else {
            format!("/wrapped/{}?{q}", self.report.year)
        }
    }
    pub(crate) fn medium_href(&self, medium: Option<&MediaType>) -> String {
        self.breakdown_href(medium, None, false)
    }
    pub(crate) fn page_href(&self, page: &usize, append: bool) -> String {
        self.breakdown_href(self.filter.medium.as_ref(), Some(*page), append)
    }
}

fn fmt_rt(m: &Option<i64>) -> String {
    format_runtime(*m)
}
fn fmt_media(m: &MediaType) -> &'static str {
    media_display_label(*m)
}
fn fmt_pct(a: &usize, b: &usize) -> u8 {
    pct(*a, *b)
}

crate::http::tpl!(WrappedPage<'a>, "wrapped.html", view: &'a WrappedView<'a>, nav: PrimaryNav);
crate::http::tpl!(BreakdownFragment<'a>, "wrapped-breakdown.html", view: &'a WrappedView<'a>);
crate::http::tpl!(WallChunkFragment<'a>, "wrapped-wall-chunk.html", view: &'a WrappedView<'a>);
