use crate::features::search::{MediaSearchOutcome, UnifiedMedia};
use serde_json::{Value, json};

pub(super) fn search_json(outcome: &MediaSearchOutcome) -> Value {
    match outcome {
        MediaSearchOutcome::Results {
            results,
            page,
            total_pages,
            total_results,
        } => json!({
            "success": true,
            "results": results.iter().map(hit_json).collect::<Vec<_>>(),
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

fn hit_json(hit: &UnifiedMedia) -> Value {
    let mut value = json!({
        "provider": hit.provider.as_str(),
        "providerId": hit.id,
        "mediaType": hit.media_type.as_str(),
        "title": hit.title,
        "posterImage": hit.poster,
    });
    if let Some(release_date) = &hit.release_date {
        value["releaseDate"] = Value::String(release_date.clone());
    }
    if let Some(year) = &hit.year {
        value["year"] = Value::String(year.clone());
    }
    if let Some(overview) = &hit.overview {
        value["overview"] = Value::String(overview.clone());
    }
    if let Some(authors) = &hit.authors {
        value["authors"] = json!(authors);
    }
    value
}
