//! Multi-item series expansions: TMDB TV shows/episodes and ComicVine volumes/issues.

use crate::database::entities::watchlist_items;
use crate::integrations::{
    comicvine::{ComicIssue, ComicvineCatalog, ComicvineFailure},
    tmdb::{TmdbCatalog, TmdbEpisode, TmdbFailure},
};
use futures::stream::{self, StreamExt, TryStreamExt};
use sea_orm::Set;

use super::super::{MediaType, Watchlists};
use super::persist;
use super::providers::{
    ALREADY_IN_WATCHLIST, add_single, base_item, nonempty, persist_and_map, provider_error,
    tmdb_error,
};
use super::{
    ComicParent, InsertionIntent, Unchanged, WatchlistWriteResult, WriteFailure, internal_error,
};

const SEASON_CONCURRENCY: usize = 5;

fn comicvine_error(failure: ComicvineFailure) -> WatchlistWriteResult {
    if matches!(failure, ComicvineFailure::NotConfigured) {
        provider_error(true, "ComicVine ", "Comic")
    } else {
        provider_error(false, "", "ComicVine")
    }
}

pub(super) async fn add_volume(
    lists: &Watchlists,
    catalog: &dyn ComicvineCatalog,
    watchlist_id: i64,
    volume_id: &str,
    title: &str,
    insertion: Option<InsertionIntent>,
) -> WatchlistWriteResult {
    let parent_id = format!("comicvine:{volume_id}");
    let existing = match persist::existing_parent_item_ids(
        lists,
        watchlist_id,
        MediaType::Comic,
        "comicvine",
        &parent_id,
    )
    .await
    {
        Ok(existing) => existing,
        Err(error) => return internal_error(error),
    };
    let (title, issues) = if title.is_empty() {
        match tokio::try_join!(catalog.volume(volume_id), catalog.issues(volume_id)) {
            Ok((volume, issues)) => (volume.title, issues),
            Err(failure) => return comicvine_error(failure),
        }
    } else {
        let issues = match catalog.issues(volume_id).await {
            Ok(issues) => issues,
            Err(failure) => return comicvine_error(failure),
        };
        (title.to_owned(), issues)
    };
    let items: Vec<_> = issues
        .into_iter()
        .filter(|issue| !existing.contains(&issue.id))
        .map(|issue| comic_item(issue, parent_id.clone(), title.clone()))
        .collect();
    let had_existing = !existing.is_empty();
    let unchanged = if had_existing {
        "No new issues found for this volume"
    } else {
        "No issues found for this volume"
    };
    let added = |count| {
        let prefix = if had_existing { "new " } else { "" };
        let label = if count == 1 { "issue" } else { "issues" };
        format!("Added {count} {prefix}{label} to watchlist")
    };
    let empty = Unchanged::NoNewItems(unchanged.into());
    persist_and_map(lists, watchlist_id, &items, insertion, added, empty).await
}

pub(super) async fn add_issue(
    lists: &Watchlists,
    catalog: &dyn ComicvineCatalog,
    watchlist_id: i64,
    issue_id: &str,
    parent: Option<&ComicParent>,
    insertion: Option<InsertionIntent>,
) -> WatchlistWriteResult {
    add_single(
        lists,
        watchlist_id,
        issue_id,
        MediaType::Comic,
        insertion,
        "Added 1 issue to watchlist",
        async {
            let detail = catalog.issue(issue_id).await.map_err(comicvine_error)?;
            let parent_title = nonempty(detail.parent_title.as_deref())
                .or_else(|| parent.and_then(|parent| nonempty(parent.title.as_deref())))
                .unwrap_or("Unknown Volume")
                .to_owned();
            let parent_id = nonempty(Some(&detail.parent_id))
                .or_else(|| parent.and_then(|parent| parent.provider_id.as_deref()))
                .unwrap_or_default();
            Ok(comic_item(
                detail.issue,
                format!("comicvine:{parent_id}"),
                parent_title,
            ))
        },
    )
    .await
}

fn comic_item(
    issue: ComicIssue,
    parent_id: String,
    parent_title: String,
) -> watchlist_items::ActiveModel {
    let mut item = base_item(
        issue.id,
        "comicvine",
        MediaType::Comic,
        issue.title,
        issue.poster,
        issue.cover_date,
    );
    item.parent_id = Set(Some(parent_id));
    item.parent_title = Set(Some(parent_title));
    item.episode = Set(issue.issue_number);
    item.vote_average = Set(Some(0.0));
    item
}

pub(super) async fn add_show(
    lists: &Watchlists,
    catalog: &dyn TmdbCatalog,
    watchlist_id: i64,
    show_id: u64,
    title: &str,
    insertion: Option<InsertionIntent>,
) -> WatchlistWriteResult {
    let (name, poster_path, episodes) = match load_show(catalog, show_id).await {
        Ok(loaded) => loaded,
        Err(failure) => return tmdb_error(failure),
    };
    if episodes.is_empty() {
        return WatchlistWriteResult::NoNewItems {
            message: "No episodes found for this show".into(),
        };
    }
    let show_title = nonempty(name.as_deref())
        .or_else(|| nonempty(Some(title)))
        .unwrap_or_default();
    let items = map_episodes(&episodes, show_id, show_title, poster_path.as_deref());
    persist_episodes(lists, watchlist_id, show_id, items, insertion, false).await
}

pub(super) async fn add_episode(
    lists: &Watchlists,
    catalog: &dyn TmdbCatalog,
    watchlist_id: i64,
    episode_id: u64,
    show_id: u64,
    show_title: Option<&str>,
    insertion: Option<InsertionIntent>,
) -> WatchlistWriteResult {
    let episode_id_text = episode_id.to_string();
    match persist::media_exists(lists, watchlist_id, &episode_id_text, MediaType::Episode).await {
        Ok(true) => {
            return WatchlistWriteResult::Duplicate {
                message: ALREADY_IN_WATCHLIST.into(),
            };
        }
        Ok(false) => {}
        Err(error) => return internal_error(error),
    }
    let (name, poster_path, episodes) = match load_show(catalog, show_id).await {
        Ok(loaded) => loaded,
        Err(failure) => return tmdb_error(failure),
    };
    let Some(episode) = episodes
        .iter()
        .find(|episode| episode.id == episode_id_text)
    else {
        return WatchlistWriteResult::failed(
            WriteFailure::NotFound,
            "TMDB episode was not found for this show.",
        );
    };
    let show_title = nonempty(name.as_deref())
        .or_else(|| nonempty(show_title))
        .unwrap_or("Unknown Show");
    let items = map_episodes(
        std::slice::from_ref(episode),
        show_id,
        show_title,
        poster_path.as_deref(),
    );
    persist_episodes(lists, watchlist_id, show_id, items, insertion, true).await
}

async fn load_show(
    catalog: &dyn TmdbCatalog,
    show_id: u64,
) -> Result<(Option<String>, Option<String>, Vec<TmdbEpisode>), TmdbFailure> {
    let show = catalog.show(show_id).await?;
    let seasons: Vec<i64> = show
        .seasons
        .into_iter()
        .filter(|season| *season != 0)
        .collect();
    let lists: Vec<Vec<TmdbEpisode>> = stream::iter(seasons)
        .map(|season| catalog.season(show_id, season))
        .buffered(SEASON_CONCURRENCY)
        .try_collect()
        .await?;
    Ok((
        show.name,
        show.poster_path,
        lists.into_iter().flatten().collect(),
    ))
}

fn map_episodes(
    episodes: &[TmdbEpisode],
    show_id: u64,
    show_title: &str,
    show_poster: Option<&str>,
) -> Vec<watchlist_items::ActiveModel> {
    let parent_id = format!("tmdb:{show_id}");
    episodes
        .iter()
        .map(|episode| {
            let mut item = base_item(
                episode.id.clone(),
                "tmdb",
                MediaType::Episode,
                episode.name.clone(),
                episode
                    .still_path
                    .clone()
                    .or_else(|| show_poster.map(str::to_owned)),
                episode.air_date.clone(),
            );
            item.parent_id = Set(Some(parent_id.clone()));
            item.parent_title = Set(Some(show_title.to_owned()));
            item.season = Set(Some(episode.season_number));
            item.episode = Set(Some(episode.episode_number.to_string()));
            item.vote_average = Set(Some(episode.vote_average));
            item.runtime = Set(Some(episode.runtime));
            item
        })
        .collect()
}

async fn persist_episodes(
    lists: &Watchlists,
    watchlist_id: i64,
    show_id: u64,
    items: Vec<watchlist_items::ActiveModel>,
    insertion: Option<InsertionIntent>,
    single: bool,
) -> WatchlistWriteResult {
    let parent_id = format!("tmdb:{show_id}");
    let existing = match persist::existing_parent_item_ids(
        lists,
        watchlist_id,
        MediaType::Episode,
        "tmdb",
        &parent_id,
    )
    .await
    {
        Ok(existing) => existing,
        Err(error) => return internal_error(error),
    };
    let items: Vec<_> = items
        .into_iter()
        .filter(|item| !existing.contains(item.tmdb_id.as_ref()))
        .collect();
    let unchanged = if single {
        Unchanged::Duplicate(ALREADY_IN_WATCHLIST.into())
    } else {
        Unchanged::NoNewItems("No new episodes found for this show".into())
    };
    if items.is_empty() {
        return WatchlistWriteResult::from_count(0, "", unchanged);
    }
    let added = |count| {
        if single {
            "Added 1 episode to watchlist".into()
        } else {
            let label = if count == 1 {
                "new episode"
            } else {
                "new episodes"
            };
            format!("Added {count} {label} to watchlist")
        }
    };
    persist_and_map(lists, watchlist_id, &items, insertion, added, unchanged).await
}
