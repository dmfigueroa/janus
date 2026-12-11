//! Search result envelopes for the MCP `search_media` tool.

use crate::features::search::{MediaSearchOutcome, UnifiedMedia};
use serde_json::{Value, json};

pub(super) fn outcome_json(outcome: MediaSearchOutcome) -> Value {
    match outcome {
        MediaSearchOutcome::Results {
            results,
            page,
            total_pages,
            total_results,
        } => json!({
            "success": true,
            "results": results.into_iter().map(hit_json).collect::<Vec<_>>(),
            "page": page,
            "totalPages": total_pages,
            "totalResults": total_results,
        }),
        rejected => json!({
            "success": false,
            "code": rejected.status(),
            "message": rejected.message().unwrap_or(""),
        }),
    }
}

fn hit_json(hit: UnifiedMedia) -> Value {
    let mut value = json!({
        "provider": hit.provider.as_str(),
        "providerId": hit.id,
        "mediaType": hit.media_type.as_str(),
        "title": hit.title,
        "posterImage": hit.poster,
    });
    if let Some(release_date) = hit.release_date {
        value["releaseDate"] = Value::String(release_date);
    }
    if let Some(year) = hit.year {
        value["year"] = Value::String(year);
    }
    if let Some(overview) = hit.overview {
        value["overview"] = Value::String(overview);
    }
    value
}
