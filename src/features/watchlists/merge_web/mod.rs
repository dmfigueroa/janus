//! Home merge dialog: confirmation fragment and one immediate merge.

mod present;

use super::Watchlists;
use super::choices::CountedWatchlist;
use super::merge::{MergeOutcome, MergeRejection, MergeRequest};
use crate::http::{Representation, ResponseFormat};
use axum::{
    body::Body,
    extract::{RawQuery, Request, State},
    http::{StatusCode, header},
    response::Response,
};
use form_urlencoded::parse;
use present::{
    Draft, Listed, destination_from_mode, dialog_json, form_html, internal, merged, refuse,
    row_from,
};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct MergeFields {
    source_watchlist_ids: Vec<i64>,
    target_mode: String,
    new_watchlist_name: String,
    target_watchlist_id: Option<i64>,
}

pub async fn merge_form(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    RawQuery(query): RawQuery,
) -> Response {
    let ids = repeated_ids(query.as_deref().unwrap_or(""), "ids");
    let listed = match load_listed(&lists, &ids).await {
        Ok(listed) => listed,
        Err(error) => return internal(format, error),
    };
    if ids.is_empty() {
        return refuse(
            format,
            &listed,
            Draft::default(),
            StatusCode::BAD_REQUEST,
            "validation_error",
            present::SOURCES_MESSAGE,
        );
    }
    if listed.missing {
        return refuse(
            format,
            &listed,
            Draft::default(),
            StatusCode::NOT_FOUND,
            "not_found",
            MergeRejection::NOT_FOUND_MESSAGE,
        );
    }
    if format.representation() == Representation::Json {
        return dialog_json(&listed);
    }
    form_html(&listed, &Draft::default(), None, None)
}

pub async fn merge_submit(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    request: Request<Body>,
) -> Response {
    let json = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("application/json"));
    let body = request.into_body();
    let bytes = http_body_util::BodyExt::collect(body)
        .await
        .map(|collected| collected.to_bytes())
        .unwrap_or_default();
    let draft = if json {
        match serde_json::from_slice::<MergeFields>(&bytes) {
            Ok(fields) => Draft::new(
                fields.source_watchlist_ids,
                destination_from_mode(&fields.target_mode),
                fields.new_watchlist_name,
                fields.target_watchlist_id.unwrap_or(0),
            ),
            Err(error) => {
                return refuse(
                    format,
                    &Listed {
                        rows: Vec::new(),
                        missing: false,
                    },
                    Draft::default(),
                    StatusCode::BAD_REQUEST,
                    "validation_error",
                    &error.to_string(),
                );
            }
        }
    } else {
        draft_from_form(&bytes)
    };
    if let Some(message) = draft.web_error() {
        return refuse_loading(
            &lists,
            format,
            draft,
            StatusCode::BAD_REQUEST,
            "validation_error",
            message,
        )
        .await;
    }
    let request = match MergeRequest::try_from(draft.input()) {
        Ok(request) => request,
        Err(rejection) => {
            let message = rejection.message.clone();
            return refuse_loading(
                &lists,
                format,
                draft,
                StatusCode::BAD_REQUEST,
                rejection.code.as_str(),
                &message,
            )
            .await;
        }
    };
    apply_merge(lists, format, draft, request).await
}

async fn apply_merge(
    lists: Watchlists,
    format: ResponseFormat,
    draft: Draft,
    request: MergeRequest,
) -> Response {
    match lists.merge(request).await {
        Ok(MergeOutcome::Merged {
            target_id,
            deleted_source_ids,
        }) => merged(format, target_id, deleted_source_ids),
        Ok(MergeOutcome::Rejected(rejection)) => rejected(&lists, format, draft, rejection).await,
        Err(error) => {
            eprintln!("Watchlist merge failed: {error}");
            refuse_loading(
                &lists,
                format,
                draft,
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                present::FAILED_MESSAGE,
            )
            .await
        }
    }
}

async fn rejected(
    lists: &Watchlists,
    format: ResponseFormat,
    draft: Draft,
    rejection: MergeRejection,
) -> Response {
    let status = if rejection.code.as_str() == "not_found" {
        StatusCode::NOT_FOUND
    } else {
        StatusCode::BAD_REQUEST
    };
    refuse_loading(
        lists,
        format,
        draft,
        status,
        rejection.code.as_str(),
        &rejection.message,
    )
    .await
}

async fn refuse_loading(
    lists: &Watchlists,
    format: ResponseFormat,
    draft: Draft,
    status: StatusCode,
    code: &'static str,
    message: &str,
) -> Response {
    if format.representation() == Representation::Json {
        return refuse(
            format,
            &Listed {
                rows: Vec::new(),
                missing: false,
            },
            draft,
            status,
            code,
            message,
        );
    }
    let listed = match load_listed(lists, &draft.sources).await {
        Ok(listed) => listed,
        Err(error) => return internal(format, error),
    };
    refuse(format, &listed, draft, status, code, message)
}

async fn load_listed(lists: &Watchlists, ids: &[i64]) -> Result<Listed, sea_orm::DbErr> {
    let counted = lists.counted_records_by_ids(ids).await?;
    let by_id = counted.iter().map(counted_id).collect::<HashMap<_, _>>();
    let mut rows = Vec::new();
    let mut missing = false;
    let mut seen = HashSet::new();
    for id in ids {
        if !seen.insert(*id) {
            continue;
        }
        match by_id.get(id) {
            Some(entry) => rows.push(row_from(entry)),
            None => missing = true,
        }
    }
    Ok(Listed { rows, missing })
}

fn counted_id(entry: &CountedWatchlist) -> (i64, &CountedWatchlist) {
    (entry.watchlist.id, entry)
}

fn repeated_ids(input: &str, key: &str) -> Vec<i64> {
    parse(input.as_bytes())
        .filter(|(name, _)| name == key)
        .filter_map(|(_, value)| value.parse().ok())
        .collect()
}

fn draft_from_form(bytes: &[u8]) -> Draft {
    let pairs = parse(bytes).collect::<Vec<_>>();
    let sources = pairs
        .iter()
        .filter(|(name, _)| name == "sourceWatchlistIds")
        .filter_map(|(_, value)| value.parse().ok())
        .collect();
    let value = |key: &str| {
        pairs
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.to_string())
            .unwrap_or_default()
    };
    Draft::new(
        sources,
        destination_from_mode(&value("targetMode")),
        value("newWatchlistName"),
        value("targetWatchlistId").parse().unwrap_or(0),
    )
}
