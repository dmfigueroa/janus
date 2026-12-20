use super::super::storage::ItemCounts;
use super::super::timeline::{TimelineFilters, TimelineMode, TimelineView};
use super::super::{ConditionalSnapshot, WatchlistRecord, Watchlists};
use super::{Failure, Filters, default_unwatched, failure, load_timeline};
use crate::http::{FormOrJson, not_modified_with_vary, with_html_etag};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};

const VIEW_COOKIE_NAME: &str = "janus_watchlist_view";
const INDEX_COOKIE: &str = "janus_watchlist_view=index; Path=/; Max-Age=31536000; SameSite=Lax";
const REEL_COOKIE: &str = "janus_watchlist_view=reel; Path=/; Max-Age=31536000; SameSite=Lax";

pub(super) fn resolve_mode(explicit: Option<TimelineMode>, headers: &HeaderMap) -> TimelineMode {
    explicit
        .or_else(|| {
            headers
                .get_all(header::COOKIE)
                .iter()
                .filter_map(|value| value.to_str().ok())
                .flat_map(|header_value| header_value.split(';'))
                .find_map(|pair| {
                    let (name, value) = pair.split_once('=')?;
                    (name.trim() == VIEW_COOKIE_NAME)
                        .then(|| TimelineMode::parse(value))
                        .flatten()
                })
        })
        .unwrap_or_default()
}

pub(super) fn cookie_vary_html(html: String) -> Response {
    (
        [(header::VARY, HeaderValue::from_static("Cookie"))],
        Html(html),
    )
        .into_response()
}

pub async fn detail(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Query(filters): Query<Filters>,
) -> Result<Response, Failure> {
    let (expand, after) = (filters.expand, filters.after);
    let timeline_filters = filters.timeline(&headers);
    if let Some(after) = after {
        let slice = lists
            .timeline_chunk_slice(id, &timeline_filters, after)
            .await
            .map_err(failure)?
            .ok_or((StatusCode::NOT_FOUND, "Watchlist not found"))?;
        let html = TimelineView::render_chunk_slice(&slice, &timeline_filters)
            .map_err(failure)?
            .ok_or((
                StatusCode::CONFLICT,
                "The timeline changed. Refresh the watchlist.",
            ))?;
        return Ok(cookie_vary_html(html));
    }
    let initial_rows = (!timeline_filters.mode.is_reel()
        && timeline_filters.query.trim().is_empty()
        && timeline_filters.focus.is_none()
        && expand.is_none())
    .then_some(super::super::timeline::INITIAL_ROWS as u64);
    let outcome = lists
        .detail_if_modified(
            id,
            headers.get(header::IF_NONE_MATCH),
            initial_rows,
            |watchlist, counts, revision| {
                detail_etag(
                    crate::RENDER_VERSION,
                    watchlist,
                    counts,
                    revision,
                    &timeline_filters,
                    expand,
                )
            },
        )
        .await
        .map_err(failure)?
        .ok_or((StatusCode::NOT_FOUND, "Watchlist not found"))?;
    match outcome {
        ConditionalSnapshot::NotModified { etag } => Ok(not_modified_with_vary(&etag, "Cookie")),
        ConditionalSnapshot::Snapshot { snapshot, etag } => {
            let expanded: Vec<i64> = expand.into_iter().collect();
            let html = TimelineView::with_expanded(&snapshot, &timeline_filters, &expanded)
                .render_page()
                .map_err(failure)?;
            Ok(with_html_etag(cookie_vary_html(html), &etag))
        }
    }
}

pub async fn select_focus(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    headers: HeaderMap,
    Query(filters): Query<Filters>,
) -> Result<Html<String>, Failure> {
    let mut filters = filters.timeline(&headers);
    let previous_focus = filters.focus;
    filters.focus = Some(item_id);
    let normalized_query = filters.query.trim().to_ascii_lowercase();
    let snapshot = lists
        .focus_snapshot(
            watchlist_id,
            item_id,
            previous_focus,
            &normalized_query,
            filters.unwatched,
        )
        .await
        .map_err(failure)?
        .ok_or((StatusCode::NOT_FOUND, "Watchlist not found"))?;
    TimelineView::render_focus_snapshot(&snapshot, &filters, previous_focus)
        .map(Html)
        .map_err(failure)
}

#[derive(Deserialize)]
pub struct ViewSwitchFields {
    view: TimelineMode,
    #[serde(default)]
    query: String,
    #[serde(default = "default_unwatched")]
    unwatched: bool,
    focus: Option<i64>,
}

pub async fn set_view(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    FormOrJson(fields): FormOrJson<ViewSwitchFields>,
) -> Result<Response, Failure> {
    let mut filters = TimelineFilters::new(fields.query, fields.unwatched);
    filters.focus = fields.focus;
    filters.mode = fields.view;
    let html = load_timeline(&lists, id, filters, &[])
        .await?
        .render_view_switch()
        .map_err(failure)?;
    let cookie = match fields.view {
        TimelineMode::Index => HeaderValue::from_static(INDEX_COOKIE),
        TimelineMode::Reel => HeaderValue::from_static(REEL_COOKIE),
    };
    Ok((
        [
            (header::SET_COOKIE, cookie),
            (header::VARY, HeaderValue::from_static("Cookie")),
        ],
        Html(html),
    )
        .into_response())
}

fn detail_etag(
    render_version: &str,
    watchlist: &WatchlistRecord,
    counts: ItemCounts,
    revision: i64,
    filters: &TimelineFilters,
    expand: Option<i64>,
) -> String {
    let mut hasher = Sha256::new();
    let feed_str = |hasher: &mut Sha256, text: &str| {
        hasher.update((text.len() as u64).to_le_bytes());
        hasher.update(text.as_bytes());
    };
    let feed_opt = |hasher: &mut Sha256, value: Option<&str>| match value {
        Some(text) => {
            hasher.update([1]);
            feed_str(hasher, text);
        }
        None => hasher.update([0]),
    };
    let feed_i64 = |hasher: &mut Sha256, value: Option<i64>| match value {
        Some(number) => {
            hasher.update([1]);
            hasher.update(number.to_le_bytes());
        }
        None => hasher.update([0]),
    };
    hasher.update(b"watchlist-detail-v1");
    feed_str(&mut hasher, render_version);
    hasher.update(watchlist.id.to_le_bytes());
    feed_str(&mut hasher, &watchlist.name);
    feed_opt(&mut hasher, watchlist.description.as_deref());
    feed_str(&mut hasher, watchlist.item_order_mode.as_str());
    feed_opt(&mut hasher, watchlist.paused_at.as_deref());
    feed_opt(&mut hasher, watchlist.updated_at.as_deref());
    feed_opt(&mut hasher, watchlist.last_watched_at.as_deref());
    feed_opt(&mut hasher, watchlist.last_item_added_at.as_deref());
    hasher.update(counts.total_items.to_le_bytes());
    hasher.update(counts.watched_items.to_le_bytes());
    hasher.update(revision.to_le_bytes());
    feed_str(&mut hasher, &filters.query);
    hasher.update([u8::from(filters.unwatched)]);
    feed_i64(&mut hasher, filters.focus);
    feed_i64(&mut hasher, expand);
    feed_str(&mut hasher, filters.mode.as_str());
    format!("\"{:x}\"", hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::watchlists::ItemOrderMode;

    #[test]
    fn detail_etag_changes_when_render_version_changes() {
        let watchlist = WatchlistRecord {
            id: 41,
            name: "Sample".to_owned(),
            description: None,
            created_at: "2026-01-01 00:00:00".to_owned(),
            updated_at: Some("2026-01-01 00:00:00".to_owned()),
            last_watched_at: None,
            last_item_added_at: None,
            rotation_entry_position: None,
            item_order_mode: ItemOrderMode::Release,
            paused_at: None,
        };
        let counts = ItemCounts {
            total_items: 10,
            watched_items: 4,
        };
        let filters = TimelineFilters::default();
        assert_ne!(
            detail_etag("build-a", &watchlist, counts, 0, &filters, None),
            detail_etag("build-b", &watchlist, counts, 0, &filters, None)
        );
    }
}
