use crate::features::watchlists::{
    MediaType, WatchlistItem, WatchlistRecord, WatchlistStats, WatchlistSummary,
    discovery::{GroupedTitle, ItemPage, ItemResults, SummaryPage},
};
use serde_json::{Value, json};

pub fn summary_envelope(page: SummaryPage) -> Value {
    let mut value = json!({
        "watchlists": page.watchlists.iter().map(summary_json).collect::<Vec<_>>(),
    });
    if let Some(cursor) = page.next_cursor {
        value["nextCursor"] = json!(cursor);
    }
    value
}

pub fn item_envelope(page: ItemPage) -> Value {
    let mut value = match page.results() {
        ItemResults::Items(items) => json!({
            "items": items.iter().map(item_projection).collect::<Vec<_>>(),
        }),
        ItemResults::Titles(titles) => json!({
            "titles": titles.iter().map(title_json).collect::<Vec<_>>(),
        }),
    };
    if let Some(cursor) = page.next_cursor() {
        value["nextCursor"] = json!(cursor);
    }
    if let Some(watchlist) = page.watchlist() {
        value["watchlist"] = summary_json(watchlist);
    }
    if let Some(token) = page.order_token() {
        value["orderToken"] = json!(token);
    }
    value
}

fn stored_item_json(item: &WatchlistItem) -> Value {
    json!({
        "id": item.id,
        "tmdbId": item.tmdb_id,
        "source": item.source,
        "mediaType": item.media_type.as_str(),
        "title": item.title,
        "parentId": item.parent_id,
        "parentTitle": item.parent_title,
        "episode": item.episode,
        "posterPath": item.poster_path,
        "releaseDate": item.release_date,
        "addedAt": item.added_at,
        "watchlistId": item.watchlist_id,
        "season": item.season,
        "runtime": item.runtime,
        "customRank": item.custom_rank,
        "voteAverage": item.vote_average,
        "isWatched": item.is_watched,
        "authors": item.authors,
    })
}

fn item_projection(item: &WatchlistItem) -> Value {
    json!({
        "id": item.id,
        "watchlistId": item.watchlist_id,
        "provider": item.source,
        "providerId": item.tmdb_id,
        "mediaType": item.media_type.as_str(),
        "title": item.title,
        "parent": {"providerId": item.parent_id, "title": item.parent_title},
        "episode": item.episode,
        "isWatched": item.is_watched,
    })
}

fn record_json(record: &WatchlistRecord) -> Value {
    json!({
        "id": record.id,
        "name": record.name,
        "description": record.description,
        "itemOrderMode": record.item_order_mode.as_str(),
        "createdAt": record.created_at,
        "updatedAt": record.updated_at,
        "lastWatchedAt": record.last_watched_at,
        "lastItemAddedAt": record.last_item_added_at,
        "pausedAt": record.paused_at,
    })
}

fn stats_json(stats: &WatchlistStats) -> Value {
    json!({
        "totalItems": stats.total_items,
        "watchedItems": stats.watched_items,
        "progress": stats.progress,
        "nextUnwatched": stats.next_unwatched.as_ref().map(stored_item_json),
        "coverImage": stats.cover_image,
        "coverMediaType": stats.cover_media_type.map(MediaType::as_str),
    })
}

pub fn summary_json(summary: &WatchlistSummary) -> Value {
    let mut value = record_json(&summary.watchlist);
    value["stats"] = stats_json(&summary.stats);
    value
}

fn title_json(title: &GroupedTitle) -> Value {
    json!({
        "provider": title.source,
        "providerId": title.provider_id,
        "mediaType": title.media_type.as_str(),
        "title": title.title,
        "matchingItemCount": title.matching_item_count,
    })
}
