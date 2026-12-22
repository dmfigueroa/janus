//! HTTP handlers, content negotiation, and Askama presentation for `/wrapped/{year}`.

use super::cache::{CachedWrapped, WrappedCache};
use super::model::*;
use super::storage::{
    current_local_year, current_seasonal_review_year, freeze_wrapped_year, load_available_years, local_timezone_offset,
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

const COMPLETED_CHIPS_VISIBLE: usize = 6;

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
            .filter(|&m| (-720..=840).contains(&m))
            .and_then(|m| FixedOffset::east_opt(m * 60))
            .unwrap_or_else(local_timezone_offset)
    }
    fn year_url(&self, year: i32) -> String {
        self.tz.map_or_else(|| format!("/wrapped/{year}"), |tz| format!("/wrapped/{year}?tz={tz}"))
    }
}

fn fail(client: WebClient, status: StatusCode, code: &'static str, msg: &'static str) -> Response {
    if client.is_json() {
        json_error(status, code, msg)
    } else {
        vary_response(client.format, (status, msg).into_response())
    }
}

fn parse_year(raw: &str, client: WebClient) -> Result<i32, Response> {
    (raw.len() == 4 && raw.bytes().all(|b| b.is_ascii_digit()))
        .then(|| raw.parse::<i32>().ok().filter(|&y| (1970..=9999).contains(&y)))
        .flatten()
        .ok_or_else(|| fail(client, StatusCode::BAD_REQUEST, "invalid_year", "Year must be between 1970 and 9999."))
}

struct WrappedEtagKey<'a> {
    render_version: &'a str,
    cache_version: i64,
    year: i32,
    offset_seconds: i32,
    current_year: i32,
    filter: &'a BreakdownFilter,
    page: usize,
    append: bool,
    htmx: bool,
    tz_param: Option<i32>,
}

impl WrappedEtagKey<'_> {
    fn digest(&self) -> String {
        let mut hasher = Sha256::new();
        let payload = format!(
            "{}|v{}|y{}|o{}|c{}|m{:?}|mo{:?}|q{}|p{}|a{}|h{}|t{:?}",
            self.render_version,
            self.cache_version,
            self.year,
            self.offset_seconds,
            self.current_year,
            self.filter.medium.map(MediaType::as_str),
            self.filter.month,
            self.filter.query,
            self.page,
            self.append,
            self.htmx,
            self.tz_param,
        );
        hasher.update(payload.as_bytes());
        format!("\"{:x}\"", hasher.finalize())
    }
}

pub async fn index(State(lists): State<Watchlists>, Query(q): Query<WrappedQuery>, format: ResponseFormat) -> Response {
    let offset = q.offset();
    let current = current_seasonal_review_year(offset).unwrap_or_else(|| current_local_year(offset));
    if format.representation() != Representation::Json {
        return see_other_owned(q.year_url(current));
    }
    match load_available_years(&lists.0, offset).await {
        Ok(years) => json_response(StatusCode::OK, json!({ "currentYear": current, "years": years })),
        Err(err) => {
            eprintln!("Janus End index failed: {err}");
            json_error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "Unable to load Janus End years.")
        }
    }
}

pub async fn year_page(
    State(lists): State<Watchlists>,
    State(cache): State<WrappedCache>,
    Path(raw_year): Path<String>,
    Query(q): Query<WrappedQuery>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let client = WebClient::from(&headers, format);
    let year = match parse_year(&raw_year, client) {
        Ok(y) => y,
        Err(res) => return res,
    };
    let offset = q.offset();
    let filter = BreakdownFilter {
        medium: MediaType::parse(q.medium.trim()),
        month: q.month.trim().parse::<u8>().ok().filter(|&m| (1..=12).contains(&m)),
        query: q.q.trim().to_owned(),
    };
    let page = q.page.unwrap_or(1);
    let is_append = q.is_append();
    let current_year = current_local_year(offset);

    if !client.is_json()
        && let Some(if_none_match) = headers.get(header::IF_NONE_MATCH)
        && let Ok(version) = cache.cache_version(&lists.0).await
    {
        let etag = WrappedEtagKey {
            render_version: crate::RENDER_VERSION,
            cache_version: version,
            year,
            offset_seconds: offset.local_minus_utc(),
            current_year,
            filter: &filter,
            page,
            append: is_append,
            htmx: client.htmx,
            tz_param: q.tz,
        }
        .digest();
        if if_none_match_matches(Some(if_none_match), &etag) {
            return not_modified_with_vary(&etag, if client.htmx { API_VARY } else { format.vary() });
        }
    }

    let (version, cached) = match cache.load_year(&lists.0, year, offset).await {
        Ok(loaded) => loaded,
        Err(err) => {
            eprintln!("Wrapped load failed for {year}: {err}");
            return fail(client, StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "Unable to load year in review.");
        }
    };

    if client.is_json() {
        let filtered = filter.filter_items_indexed(&cached.loaded.report.items, &cached.item_search_index);
        let (page_items, pagination) = WallPagination::paginate(&filtered, page, POSTER_WALL_PAGE_SIZE);
        let completed_watchlists = filter.filter_completed_watchlists_indexed(
            &cached.loaded.report.completed_watchlists,
            &cached.completed_watchlist_search,
        );
        return json_response(
            StatusCode::OK,
            json!({
                "report": &cached.loaded.report,
                "availableYears": &cached.loaded.available_years,
                "canFreeze": cached.loaded.can_freeze,
                "filteredItems": page_items,
                "pagination": pagination,
                "filteredCompletedWatchlists": completed_watchlists,
            }),
        );
    }

    let etag = WrappedEtagKey {
        render_version: crate::RENDER_VERSION,
        cache_version: version,
        year,
        offset_seconds: offset.local_minus_utc(),
        current_year,
        filter: &filter,
        page,
        append: is_append,
        htmx: client.htmx,
        tz_param: q.tz,
    }
    .digest();
    let view = WrappedView::build(&cached, filter, page, q.tz, client.htmx && is_append);
    if client.htmx {
        let response = if is_append {
            render_api_template(StatusCode::OK, WallChunkFragment { view: &view }, "Unable to render items.")
        } else {
            render_api_template(StatusCode::OK, BreakdownFragment { view: &view }, "Unable to render breakdown.")
        };
        return with_html_etag(response, &etag);
    }
    let response = vary_response(
        format,
        render_template(StatusCode::OK, &WrappedPage { view: &view, nav: PrimaryNav::none() }, "Unable to render."),
    );
    with_html_etag(response, &etag)
}

pub async fn freeze_year(
    State(lists): State<Watchlists>,
    Path(raw_year): Path<String>,
    Query(q): Query<WrappedQuery>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let client = WebClient::from(&headers, format);
    let year = match parse_year(&raw_year, client) {
        Ok(y) => y,
        Err(res) => return res,
    };
    match freeze_wrapped_year(&lists.0, year, q.offset()).await {
        Ok(report) if client.is_json() => {
            json_response(StatusCode::OK, json!({ "success": true, "code": "frozen", "report": report }))
        }
        Ok(_) => see_other_owned(q.year_url(year)),
        Err(err) => {
            eprintln!("Wrapped freeze failed for {year}: {err}");
            fail(client, StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "Unable to freeze snapshot.")
        }
    }
}

pub(crate) struct WallEntry<'a> {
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
    pub(crate) wall_entries: Vec<WallEntry<'a>>,
    pub(crate) wall_pagination: WallPagination,
    pub(crate) completed_watchlists: Vec<&'a CompletedWatchlist>,
    pub(crate) completed_shows: Vec<&'a CompletedShow>,
}

impl<'a> WrappedView<'a> {
    fn build(
        cached: &'a CachedWrapped,
        filter: BreakdownFilter,
        page: usize,
        tz_param: Option<i32>,
        chunk_only: bool,
    ) -> Self {
        let report = &cached.loaded.report;
        let query = filter.query.trim().to_ascii_lowercase();
        let matched_indices: Vec<usize> = report
            .items
            .iter()
            .enumerate()
            .filter(|(idx, entry)| {
                filter.medium.is_none_or(|media| entry.media_type == media)
                    && filter.month.is_none_or(|month| entry.occurred_month == month)
                    && (query.is_empty()
                        || cached.item_search_index.get(*idx).is_some_and(|haystack| haystack.contains(&query)))
            })
            .map(|(idx, _)| idx)
            .collect();
        let (page_indices, wall_pagination) = WallPagination::paginate(&matched_indices, page, POSTER_WALL_PAGE_SIZE);
        let wall_entries: Vec<WallEntry<'a>> = page_indices
            .iter()
            .map(|&idx| WallEntry {
                item: &report.items[idx],
                poster_url: cached.item_poster_urls.get(idx).map_or("", String::as_str),
            })
            .collect();
        let (completed_watchlists, completed_shows) = if chunk_only {
            (Vec::new(), Vec::new())
        } else {
            (
                filter.filter_completed_watchlists_indexed(
                    &report.completed_watchlists,
                    &cached.completed_watchlist_search,
                ),
                filter.filter_completed_shows_indexed(&report.completed_shows, &cached.completed_show_search),
            )
        };
        Self {
            cached,
            available_years: &cached.loaded.available_years,
            can_freeze: cached.loaded.can_freeze,
            origin_label: &cached.origin_label,
            report,
            filter,
            tz_param,
            wall_entries,
            wall_pagination,
            completed_watchlists,
            completed_shows,
        }
    }

    pub(crate) fn visible_chip_limit(&self) -> usize {
        COMPLETED_CHIPS_VISIBLE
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
