//! ComicVine volume expansion and single-issue addition.
//!
//! The existing-issue read, the volume title fetch, and the issue pages all
//! finish before [`super::persist::persist_items`] opens its write transaction.

use crate::database::entities::watchlist_items;
use sea_orm::Set;
use std::collections::HashSet;

use sea_orm::{ColumnTrait, DbErr, EntityTrait, QueryFilter, QuerySelect};

use crate::integrations::comicvine::{ComicIssue, ComicvineCatalog};

use super::super::MediaType;
use super::persist::{self, PersistResult};
use super::request::{ComicParent, InsertionIntent};
use super::{
    Unchanged, WatchlistWriteResult, Watchlists, WriteFailure, comicvine_failure, internal_error,
};

pub(super) async fn add_volume(
    lists: &Watchlists,
    catalog: &dyn ComicvineCatalog,
    watchlist_id: i64,
    volume_id: &str,
    title: &str,
    insertion: Option<InsertionIntent>,
) -> WatchlistWriteResult {
    let existing = match existing_issue_ids(lists, watchlist_id, volume_id).await {
        Ok(existing) => existing,
        Err(error) => return internal_error(error),
    };
    let (title, issues) = if title.is_empty() {
        match tokio::try_join!(catalog.volume(volume_id), catalog.issues(volume_id)) {
            Ok((volume, issues)) => (volume.title, issues),
            Err(failure) => return comicvine_failure(failure),
        }
    } else {
        match catalog.issues(volume_id).await {
            Ok(issues) => (title.to_owned(), issues),
            Err(failure) => return comicvine_failure(failure),
        }
    };
    let parent_id = format!("comicvine:{volume_id}");
    let items = new_issues(issues, &existing, &parent_id, &title);
    persist_issues(lists, watchlist_id, &items, insertion, existing.len()).await
}

pub(super) async fn add_issue(
    lists: &Watchlists,
    catalog: &dyn ComicvineCatalog,
    watchlist_id: i64,
    issue_id: &str,
    parent: Option<&ComicParent>,
    insertion: Option<InsertionIntent>,
) -> WatchlistWriteResult {
    match persist::media_exists(lists, watchlist_id, issue_id, MediaType::Comic).await {
        Ok(true) => {
            return WatchlistWriteResult::Duplicate {
                message: "Already in watchlist".into(),
            };
        }
        Ok(false) => {}
        Err(error) => return internal_error(error),
    }
    let detail = match catalog.issue(issue_id).await {
        Ok(detail) => detail,
        Err(failure) => return comicvine_failure(failure),
    };
    let parent_title = nonempty(detail.parent_title.as_deref())
        .or_else(|| parent.and_then(|parent| nonempty(parent.title.as_deref())))
        .unwrap_or("Unknown Volume")
        .to_owned();
    let parent_id = if detail.parent_id.is_empty() {
        parent
            .and_then(|parent| parent.provider_id.as_deref())
            .unwrap_or_default()
            .to_owned()
    } else {
        detail.parent_id.clone()
    };
    let item = item(detail.issue, format!("comicvine:{parent_id}"), parent_title);
    match persist::persist_items(lists, watchlist_id, &[item], insertion).await {
        Ok(PersistResult::Inserted(count)) => WatchlistWriteResult::from_count(
            count,
            "Added 1 issue to watchlist",
            Unchanged::Duplicate("Already in watchlist".into()),
        ),
        Ok(PersistResult::Destination(failure)) => super::from_destination(failure),
        Ok(PersistResult::InvalidReference { reference_item_id }) => WatchlistWriteResult::failed(
            WriteFailure::InvalidReference,
            persist::invalid_reference_message(reference_item_id),
        ),
        Err(error) => internal_error(error),
    }
}

fn new_issues(
    issues: Vec<ComicIssue>,
    existing: &HashSet<String>,
    parent_id: &str,
    parent_title: &str,
) -> Vec<watchlist_items::ActiveModel> {
    issues
        .into_iter()
        .filter(|issue| !existing.contains(&issue.id))
        .map(|issue| item(issue, parent_id.to_owned(), parent_title.to_owned()))
        .collect()
}

fn item(
    issue: ComicIssue,
    parent_id: String,
    parent_title: String,
) -> watchlist_items::ActiveModel {
    watchlist_items::ActiveModel {
        tmdb_id: Set(issue.id),
        source: Set("comicvine".to_owned()),
        media_type: Set(MediaType::Comic),
        title: Set(issue.title),
        parent_id: Set(Some(parent_id)),
        parent_title: Set(Some(parent_title)),
        season: Set(None),
        episode: Set(issue.issue_number),
        poster_path: Set(issue.poster),
        release_date: Set(issue.cover_date),
        vote_average: Set(Some(0.0)),
        runtime: Set(Some(0)),
        authors: Set(None),
        ..Default::default()
    }
}

async fn persist_issues(
    lists: &Watchlists,
    watchlist_id: i64,
    items: &[watchlist_items::ActiveModel],
    insertion: Option<InsertionIntent>,
    existing_count: usize,
) -> WatchlistWriteResult {
    match persist::persist_items(lists, watchlist_id, items, insertion).await {
        Ok(PersistResult::Inserted(count)) => WatchlistWriteResult::from_count(
            count,
            added_message(count, existing_count),
            Unchanged::NoNewItems(no_new_message(existing_count).into()),
        ),
        Ok(PersistResult::Destination(failure)) => super::from_destination(failure),
        Ok(PersistResult::InvalidReference { reference_item_id }) => WatchlistWriteResult::failed(
            WriteFailure::InvalidReference,
            persist::invalid_reference_message(reference_item_id),
        ),
        Err(error) => internal_error(error),
    }
}

fn added_message(count: u64, existing_count: usize) -> String {
    let prefix = if existing_count > 0 { "new " } else { "" };
    let label = if count == 1 { "issue" } else { "issues" };
    format!("Added {count} {prefix}{label} to watchlist")
}

fn no_new_message(existing_count: usize) -> &'static str {
    if existing_count > 0 {
        "No new issues found for this volume"
    } else {
        "No issues found for this volume"
    }
}

fn nonempty(value: Option<&str>) -> Option<&str> {
    value.filter(|text| !text.is_empty())
}

async fn existing_issue_ids(
    lists: &Watchlists,
    watchlist_id: i64,
    volume_id: &str,
) -> Result<HashSet<String>, DbErr> {
    let parent_id = format!("comicvine:{volume_id}");
    let ids: Vec<String> = watchlist_items::Entity::find()
        .select_only()
        .column(watchlist_items::Column::TmdbId)
        .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
        .filter(watchlist_items::Column::MediaType.eq(MediaType::Comic))
        .filter(watchlist_items::Column::Source.eq("comicvine"))
        .filter(watchlist_items::Column::ParentId.eq(parent_id))
        .into_tuple()
        .all(&lists.0)
        .await?;
    Ok(ids.into_iter().collect())
}
