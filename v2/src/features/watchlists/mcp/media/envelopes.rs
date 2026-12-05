use super::payloads::positive_int;
use crate::features::watchlists::addition::{CustomMediaType, WatchlistWriteResult, WriteFailure};
use serde_json::{Value, json};

const PROVIDERS: &[&str] = &["tmdb", "rawg", "google_books", "comicvine", "anilist"];

pub(super) struct Identity {
    watchlist_id: Option<i64>,
    provider: Option<String>,
    provider_id: Option<String>,
}

pub(super) fn identity(entry: &Value) -> Identity {
    let object = entry.as_object();
    Identity {
        watchlist_id: object.and_then(|entry| positive_int(entry.get("watchlistId"))),
        provider: object
            .and_then(|entry| entry.get("provider"))
            .and_then(Value::as_str)
            .filter(|provider| PROVIDERS.contains(provider))
            .map(str::to_owned),
        provider_id: object
            .and_then(|entry| entry.get("providerId"))
            .and_then(Value::as_str)
            .map(str::to_owned),
    }
}

pub(super) fn result_json(
    index: usize,
    identity: &Identity,
    outcome: &WatchlistWriteResult,
) -> Value {
    let mut value = json!({
        "index": index,
        "success": outcome.success(),
        "code": outcome.code(),
        "message": outcome.message(),
        "affectedCount": outcome.affected_count(),
    });
    if let Some(watchlist_id) = identity.watchlist_id {
        value["watchlistId"] = json!(watchlist_id);
    }
    if let Some(provider) = &identity.provider {
        value["provider"] = json!(provider);
    }
    if let Some(provider_id) = &identity.provider_id {
        value["providerId"] = json!(provider_id);
    }
    value
}

pub(super) fn validation_error(message: impl Into<String>) -> WatchlistWriteResult {
    WatchlistWriteResult::failed(WriteFailure::ValidationError, message)
}

pub(super) struct CustomIdentity {
    watchlist_id: Option<Value>,
    media_type: Option<CustomMediaType>,
}

pub(super) fn custom_identity(entry: &Value) -> CustomIdentity {
    let object = entry.as_object();
    CustomIdentity {
        watchlist_id: object
            .and_then(|entry| entry.get("watchlistId"))
            .filter(|value| value.is_number())
            .cloned(),
        media_type: object
            .and_then(|entry| entry.get("mediaType"))
            .and_then(Value::as_str)
            .and_then(CustomMediaType::parse),
    }
}

pub(super) fn custom_result_json(
    index: usize,
    identity: &CustomIdentity,
    outcome: &WatchlistWriteResult,
) -> Value {
    if matches!(
        outcome,
        WatchlistWriteResult::Failed {
            code: WriteFailure::InternalError,
            ..
        }
    ) {
        return json!({
            "index": index,
            "success": false,
            "code": "internal_error",
            "message": "The operation failed unexpectedly. Verify its state before retrying.",
        });
    }
    let mut value = json!({
        "index": index,
        "success": outcome.success(),
        "code": outcome.code(),
        "message": outcome.message(),
        "affectedCount": outcome.affected_count(),
    });
    if let Some(watchlist_id) = &identity.watchlist_id {
        value["watchlistId"] = watchlist_id.clone();
    }
    if let Some(media_type) = identity.media_type {
        value["mediaType"] = json!(media_type.as_str());
    }
    value
}
