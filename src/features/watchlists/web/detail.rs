use super::super::storage::ItemCounts;
use super::super::timeline::TimelineView;
use super::super::{ConditionalSnapshot, WatchlistRecord, Watchlists};
use super::{Failure, Filters, failure, view};
use crate::http::{not_modified_with_vary, with_html_etag};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::Response,
};
use sha2::{Digest, Sha256};

pub async fn detail(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Query(filters): Query<Filters>,
) -> Result<Response, Failure> {
    let expand = filters.expand;
    let timeline_filters = filters.timeline(&headers);
    let outcome = lists
        .detail_if_modified(
            id,
            headers.get(header::IF_NONE_MATCH),
            |watchlist, counts, revision| {
                detail_etag(watchlist, counts, revision, &timeline_filters, expand)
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
            Ok(with_html_etag(view::cookie_vary_html(html), &etag))
        }
    }
}

fn detail_etag(
    watchlist: &WatchlistRecord,
    counts: ItemCounts,
    revision: i64,
    filters: &super::super::timeline::TimelineFilters,
    expand: Option<i64>,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"watchlist-detail-v1");
    hash_str(&mut hasher, crate::PWA_VERSION);
    hasher.update(watchlist.id.to_le_bytes());
    hash_str(&mut hasher, &watchlist.name);
    hash_opt_str(&mut hasher, watchlist.description.as_deref());
    hash_str(&mut hasher, watchlist.item_order_mode.as_str());
    hash_opt_str(&mut hasher, watchlist.paused_at.as_deref());
    hash_opt_str(&mut hasher, watchlist.updated_at.as_deref());
    hash_opt_str(&mut hasher, watchlist.last_watched_at.as_deref());
    hash_opt_str(&mut hasher, watchlist.last_item_added_at.as_deref());
    hasher.update(counts.total_items.to_le_bytes());
    hasher.update(counts.watched_items.to_le_bytes());
    hasher.update(revision.to_le_bytes());
    hash_str(&mut hasher, &filters.query);
    hasher.update([u8::from(filters.unwatched)]);
    hash_opt_i64(&mut hasher, filters.focus);
    hash_opt_i64(&mut hasher, expand);
    hash_str(&mut hasher, filters.mode.as_str());
    format!("\"{:x}\"", hasher.finalize())
}

fn hash_str(hasher: &mut Sha256, value: &str) {
    hasher.update((value.len() as u64).to_le_bytes());
    hasher.update(value.as_bytes());
}

fn hash_opt_str(hasher: &mut Sha256, value: Option<&str>) {
    match value {
        Some(text) => {
            hasher.update([1]);
            hash_str(hasher, text);
        }
        None => hasher.update([0]),
    }
}

fn hash_opt_i64(hasher: &mut Sha256, value: Option<i64>) {
    match value {
        Some(number) => {
            hasher.update([1]);
            hasher.update(number.to_le_bytes());
        }
        None => hasher.update([0]),
    }
}
