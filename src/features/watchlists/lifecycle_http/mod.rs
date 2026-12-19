mod browse_oob;
mod cards;
mod response;

pub(crate) use cards::{rotate, undo};

use super::Watchlists;
use super::web::ListFilters;
use crate::http::{FormOrJson, ResponseFormat};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    response::Response,
};
use response::{reject, respond};
use serde::Deserialize;

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct LifecycleBody {
    surface: String,
    #[serde(rename = "lineupId")]
    lineup_id: String,
    query: String,
    cursor: String,
    #[serde(rename = "itemId")]
    item_id: Option<i64>,
    action: String,
    #[serde(rename = "previousPosition")]
    previous_position: Option<String>,
    #[serde(rename = "appliedPosition")]
    applied_position: String,
    #[serde(default, deserialize_with = "super::web::deserialize_optional_usize")]
    loaded: Option<usize>,
}

pub(super) struct Saved {
    code: &'static str,
    message: String,
    item_id: Option<i64>,
    receipt: Option<ReceiptBody>,
    notice: String,
    undo: Option<StoredUndo>,
}

pub(super) struct StoredUndo {
    item_id: i64,
    action_name: &'static str,
    previous_position: String,
    applied_position: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ReceiptBody {
    watchlist_id: i64,
    item_id: i64,
    action: &'static str,
    previous_position: Option<String>,
    applied_position: String,
}

pub(super) enum Rejection {
    NotFound,
    Conflict(&'static str, &'static str),
    BadRequest(&'static str),
    Internal,
}

impl Saved {
    pub(super) fn plain(code: &'static str, message: &'static str, notice: &'static str) -> Self {
        Self {
            code,
            message: message.to_owned(),
            item_id: None,
            receipt: None,
            notice: notice.to_owned(),
            undo: None,
        }
    }
}

pub(crate) async fn pause(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    Query(filters): Query<ListFilters>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(body): FormOrJson<LifecycleBody>,
) -> Response {
    let saved = match lists.pause_watchlist(id).await {
        Ok(super::lifecycle::LifecycleOutcome::Updated) => Saved::plain(
            "paused",
            "Watchlist paused.",
            "Watchlist paused. Removed from active rotation. Find it under Paused.",
        ),
        Ok(super::lifecycle::LifecycleOutcome::NotFound) => {
            return reject(Rejection::NotFound, &body, &headers, format);
        }
        Err(error) => {
            eprintln!("Pause failed for watchlist {id}: {error}");
            return reject(Rejection::Internal, &body, &headers, format);
        }
    };
    respond(lists, id, filters, body, headers, format, saved).await
}

pub(crate) async fn resume(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    Query(filters): Query<ListFilters>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(body): FormOrJson<LifecycleBody>,
) -> Response {
    let saved = match lists.resume_watchlist(id).await {
        Ok(super::lifecycle::LifecycleOutcome::Updated) => Saved::plain(
            "resumed",
            "Watchlist resumed.",
            "Watchlist returned to rotation.",
        ),
        Ok(super::lifecycle::LifecycleOutcome::NotFound) => {
            return reject(Rejection::NotFound, &body, &headers, format);
        }
        Err(error) => {
            eprintln!("Resume failed for watchlist {id}: {error}");
            return reject(Rejection::Internal, &body, &headers, format);
        }
    };
    respond(lists, id, filters, body, headers, format, saved).await
}

pub(crate) async fn skip(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    Query(filters): Query<ListFilters>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(body): FormOrJson<LifecycleBody>,
) -> Response {
    let saved = match lists.skip_watchlist(id).await {
        Ok(super::lifecycle::SkipOutcome::Skipped) => {
            Saved::plain("skipped", "Watchlist skipped.", "")
        }
        Ok(super::lifecycle::SkipOutcome::NotFound) => {
            return reject(Rejection::NotFound, &body, &headers, format);
        }
        Ok(super::lifecycle::SkipOutcome::Paused) => {
            return reject(
                Rejection::Conflict("validation_error", "Paused watchlists cannot be skipped."),
                &body,
                &headers,
                format,
            );
        }
        Err(error) => {
            eprintln!("Skip failed for watchlist {id}: {error}");
            return reject(Rejection::Internal, &body, &headers, format);
        }
    };
    respond(lists, id, filters, body, headers, format, saved).await
}
