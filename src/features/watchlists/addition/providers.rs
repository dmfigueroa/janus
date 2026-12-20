use super::super::{MediaType, Watchlists};
use super::order::{self, PersistResult};
use super::{
    ComicParent, CustomItemAddition, CustomItemKind, InsertionIntent, Unchanged, WatchlistWriteResult, WriteFailure,
    check_destination, from_destination, internal_error,
};
use crate::database::entities::watchlist_items;
use crate::integrations::{
    comicvine::{ComicIssue, ComicvineCatalog, ComicvineFailure},
    google_books::{GoogleBooksCatalog, GoogleBooksFailure},
    rawg::{RawgCatalog, RawgFailure},
    tmdb::{TmdbCatalog, TmdbEpisode, TmdbFailure},
};
use futures::stream::{self, StreamExt, TryStreamExt};
use sea_orm::Set;
use std::{fmt::Write as _, future::Future};

const ALREADY_IN_WATCHLIST: &str = "Already in watchlist";
const SEASON_CONCURRENCY: usize = 5;
pub const UNSUPPORTED_TV_SOURCE_MESSAGE: &str = "TV shows must come from TMDB so Janus can expand them into episodes.";

pub fn new_custom_id() -> String {
    format!("custom-{}", uuid::Uuid::new_v4())
}

pub fn custom_parent_id(parent_title: &str) -> String {
    let mut encoded = String::with_capacity(parent_title.len() + 7);
    encoded.push_str("custom:");
    for byte in parent_title.to_lowercase().bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

fn provider_error(not_configured: bool, label: &str, subject: &str) -> WatchlistWriteResult {
    if not_configured {
        WatchlistWriteResult::failed(
            WriteFailure::ProviderNotConfigured,
            format!("{subject} additions are unavailable because the {label}integration is not configured."),
        )
    } else {
        WatchlistWriteResult::failed(
            WriteFailure::ProviderUnavailable,
            format!("{subject} is temporarily unavailable. Please try again later."),
        )
    }
}

fn tmdb_error(failure: TmdbFailure) -> WatchlistWriteResult {
    provider_error(matches!(failure, TmdbFailure::NotConfigured), "", "TMDB")
}

fn comicvine_error(failure: ComicvineFailure) -> WatchlistWriteResult {
    if matches!(failure, ComicvineFailure::NotConfigured) {
        provider_error(true, "ComicVine ", "Comic")
    } else {
        provider_error(false, "", "ComicVine")
    }
}

fn nonempty(value: Option<&str>) -> Option<&str> {
    value.filter(|text| !text.is_empty())
}

async fn persist_and_map(
    lists: &Watchlists,

    watchlist_id: i64,

    items: &[watchlist_items::ActiveModel],

    insertion: Option<InsertionIntent>,

    added_message: impl FnOnce(u64) -> String,

    unchanged: Unchanged,
) -> WatchlistWriteResult {
    match order::persist_items(lists, watchlist_id, items, insertion).await {
        Ok(PersistResult::Inserted(count)) => WatchlistWriteResult::from_count(count, added_message(count), unchanged),
        Ok(PersistResult::Destination(failure)) => from_destination(failure),
        Ok(PersistResult::InvalidReference { reference_item_id }) => WatchlistWriteResult::failed(
            WriteFailure::InvalidReference,
            order::invalid_reference_message(reference_item_id),
        ),
        Err(error) => internal_error(error),
    }
}

async fn add_single<F: Future<Output = Result<watchlist_items::ActiveModel, WatchlistWriteResult>>>(
    lists: &Watchlists,

    watchlist_id: i64,

    provider_id: &str,

    media_type: MediaType,

    insertion: Option<InsertionIntent>,

    added_message: &'static str,

    fetch: F,
) -> WatchlistWriteResult {
    match order::media_exists(lists, watchlist_id, provider_id, media_type).await {
        Ok(true) => return WatchlistWriteResult::Duplicate { message: ALREADY_IN_WATCHLIST.into() },
        Ok(false) => {}
        Err(error) => return internal_error(error),
    }
    match fetch.await {
        Ok(item) => {
            persist_and_map(
                lists,
                watchlist_id,
                &[item],
                insertion,
                |_| added_message.into(),
                Unchanged::Duplicate(ALREADY_IN_WATCHLIST.into()),
            )
            .await
        }
        Err(failure) => failure,
    }
}

fn base_item(
    tmdb_id: String,

    source: &str,

    media_type: MediaType,

    title: String,

    poster_path: Option<String>,

    release_date: Option<String>,
) -> watchlist_items::ActiveModel {
    watchlist_items::ActiveModel {
        tmdb_id: Set(tmdb_id),
        source: Set(source.to_owned()),
        media_type: Set(media_type),
        title: Set(title),
        parent_id: Set(None),
        parent_title: Set(None),
        season: Set(None),
        episode: Set(None),
        poster_path: Set(poster_path),
        release_date: Set(release_date),
        vote_average: Set(None),
        runtime: Set(Some(0)),
        authors: Set(None),
        ..Default::default()
    }
}

pub(super) async fn add_movie(
    lists: &Watchlists,

    catalog: &dyn TmdbCatalog,

    watchlist_id: i64,

    tmdb_id: u64,

    insertion: Option<InsertionIntent>,
) -> WatchlistWriteResult {
    let stored_id = tmdb_id.to_string();
    add_single(lists, watchlist_id, &stored_id, MediaType::Movie, insertion, "Added to watchlist", async {
        let details = catalog.movie(tmdb_id).await.map_err(tmdb_error)?;
        let mut item = base_item(
            stored_id.clone(),
            "tmdb",
            MediaType::Movie,
            details.title,
            details.poster_path,
            details.release_date,
        );
        item.vote_average = Set(details.vote_average);
        item.runtime = Set(Some(details.runtime));
        Ok(item)
    })
    .await
}

pub(super) async fn add_game(
    lists: &Watchlists,

    catalog: &dyn RawgCatalog,

    watchlist_id: i64,

    rawg_id: &str,

    insertion: Option<InsertionIntent>,
) -> WatchlistWriteResult {
    add_single(lists, watchlist_id, rawg_id, MediaType::Game, insertion, "Added to watchlist", async {
        let details = catalog
            .game(rawg_id)
            .await
            .map_err(|failure| provider_error(matches!(failure, RawgFailure::NotConfigured), "", "RAWG"))?;
        let mut item =
            base_item(rawg_id.to_owned(), "rawg", MediaType::Game, details.title, details.poster, details.release_date);
        item.vote_average = Set(details.rating);
        Ok(item)
    })
    .await
}

pub(super) async fn add_book(
    lists: &Watchlists,

    catalog: &dyn GoogleBooksCatalog,

    watchlist_id: i64,

    google_books_id: &str,

    insertion: Option<InsertionIntent>,
) -> WatchlistWriteResult {
    add_single(lists, watchlist_id, google_books_id, MediaType::Book, insertion, "Added to watchlist", async {
        let details = catalog.book(google_books_id).await.map_err(|failure| {
            provider_error(matches!(failure, GoogleBooksFailure::NotConfigured), "", "Google Books")
        })?;
        let mut item = base_item(
            google_books_id.to_owned(),
            "google_books",
            MediaType::Book,
            details.title,
            details.poster,
            details.release_date,
        );
        item.vote_average = Set(details.rating);
        item.authors = Set(details.authors.map(Into::into));
        Ok(item)
    })
    .await
}

pub async fn add_custom_item(lists: &Watchlists, addition: &CustomItemAddition) -> WatchlistWriteResult {
    if let Err(failure) = check_destination(lists, addition.watchlist_id, addition.insertion).await {
        return failure;
    }
    let (media_type, parent_id, parent_title, episode) = match &addition.kind {
        CustomItemKind::Movie => (MediaType::Movie, None, None, None),
        CustomItemKind::Book => (MediaType::Book, None, None, None),
        CustomItemKind::Game => (MediaType::Game, None, None, None),
        CustomItemKind::Comic => (MediaType::Comic, None, None, None),
        CustomItemKind::UnsupportedTelevision => {
            return WatchlistWriteResult::failed(WriteFailure::Unsupported, UNSUPPORTED_TV_SOURCE_MESSAGE);
        }
        CustomItemKind::Episode { parent_title, episode } => (
            MediaType::Episode,
            Some(custom_parent_id(parent_title)),
            Some(parent_title.clone()),
            Some(episode.clone()),
        ),
    };
    let tmdb_id = addition
        .draft_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map_or_else(new_custom_id, str::to_owned);
    let mut item = base_item(
        tmdb_id,
        "custom",
        media_type,
        addition.title.as_str().to_owned(),
        None,
        addition.release_date.as_ref().map(|date| date.as_str().to_owned()),
    );
    item.parent_id = Set(parent_id);
    item.parent_title = Set(parent_title);
    item.episode = Set(episode);
    persist_and_map(
        lists,
        addition.watchlist_id,
        &[item],
        addition.insertion,
        |_| "Added to watchlist".into(),
        Unchanged::Duplicate(ALREADY_IN_WATCHLIST.into()),
    )
    .await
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
    let existing =
        match order::existing_parent_item_ids(lists, watchlist_id, MediaType::Comic, "comicvine", &parent_id).await {
            Ok(existing) => existing,
            Err(error) => return internal_error(error),
        };
    let (title, issues) = if title.is_empty() {
        match tokio::try_join!(catalog.volume(volume_id), catalog.issues(volume_id)) {
            Ok((volume, issues)) => (volume.title, issues),
            Err(failure) => return comicvine_error(failure),
        }
    } else {
        match catalog.issues(volume_id).await {
            Ok(issues) => (title.to_owned(), issues),
            Err(failure) => return comicvine_error(failure),
        }
    };
    let items: Vec<_> = issues
        .into_iter()
        .filter(|issue| !existing.contains(&issue.id))
        .map(|issue| comic_item(issue, parent_id.clone(), title.clone()))
        .collect();
    let had_existing = !existing.is_empty();
    let unchanged =
        if had_existing { "No new issues found for this volume" } else { "No issues found for this volume" };
    let added = |count| {
        format!(
            "Added {count} {}{} to watchlist",
            if had_existing { "new " } else { "" },
            if count == 1 { "issue" } else { "issues" }
        )
    };
    persist_and_map(lists, watchlist_id, &items, insertion, added, Unchanged::NoNewItems(unchanged.into())).await
}

pub(super) async fn add_issue(
    lists: &Watchlists,

    catalog: &dyn ComicvineCatalog,

    watchlist_id: i64,

    issue_id: &str,

    parent: Option<&ComicParent>,

    insertion: Option<InsertionIntent>,
) -> WatchlistWriteResult {
    add_single(lists, watchlist_id, issue_id, MediaType::Comic, insertion, "Added 1 issue to watchlist", async {
        let detail = catalog.issue(issue_id).await.map_err(comicvine_error)?;
        let parent_title = nonempty(detail.parent_title.as_deref())
            .or_else(|| parent.and_then(|parent| nonempty(parent.title.as_deref())))
            .unwrap_or("Unknown Volume")
            .to_owned();
        let parent_id = nonempty(Some(&detail.parent_id))
            .or_else(|| parent.and_then(|parent| parent.provider_id.as_deref()))
            .unwrap_or_default();
        Ok(comic_item(detail.issue, format!("comicvine:{parent_id}"), parent_title))
    })
    .await
}

fn comic_item(issue: ComicIssue, parent_id: String, parent_title: String) -> watchlist_items::ActiveModel {
    let mut item = base_item(issue.id, "comicvine", MediaType::Comic, issue.title, issue.poster, issue.cover_date);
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
        return WatchlistWriteResult::NoNewItems { message: "No episodes found for this show".into() };
    }
    let show_title = nonempty(name.as_deref()).or_else(|| nonempty(Some(title))).unwrap_or_default();
    persist_episodes(
        lists,
        watchlist_id,
        show_id,
        map_episodes(&episodes, show_id, show_title, poster_path.as_deref()),
        insertion,
        false,
    )
    .await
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
    match order::media_exists(lists, watchlist_id, &episode_id_text, MediaType::Episode).await {
        Ok(true) => return WatchlistWriteResult::Duplicate { message: ALREADY_IN_WATCHLIST.into() },
        Ok(false) => {}
        Err(error) => return internal_error(error),
    }
    let (name, poster_path, episodes) = match load_show(catalog, show_id).await {
        Ok(loaded) => loaded,
        Err(failure) => return tmdb_error(failure),
    };
    let Some(episode) = episodes.iter().find(|episode| episode.id == episode_id_text) else {
        return WatchlistWriteResult::failed(WriteFailure::NotFound, "TMDB episode was not found for this show.");
    };
    let show_title = nonempty(name.as_deref()).or_else(|| nonempty(show_title)).unwrap_or("Unknown Show");
    persist_episodes(
        lists,
        watchlist_id,
        show_id,
        map_episodes(std::slice::from_ref(episode), show_id, show_title, poster_path.as_deref()),
        insertion,
        true,
    )
    .await
}

async fn load_show(
    catalog: &dyn TmdbCatalog,

    show_id: u64,
) -> Result<(Option<String>, Option<String>, Vec<TmdbEpisode>), TmdbFailure> {
    let show = catalog.show(show_id).await?;
    let seasons: Vec<i64> = show.seasons.into_iter().filter(|season| *season != 0).collect();
    let lists: Vec<Vec<TmdbEpisode>> = stream::iter(seasons)
        .map(|season| catalog.season(show_id, season))
        .buffered(SEASON_CONCURRENCY)
        .try_collect()
        .await?;
    Ok((show.name, show.poster_path, lists.into_iter().flatten().collect()))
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
            let poster = episode.still_path.clone().or_else(|| show_poster.map(str::to_owned));
            let mut item = base_item(
                episode.id.clone(),
                "tmdb",
                MediaType::Episode,
                episode.name.clone(),
                poster,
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
    let existing =
        match order::existing_parent_item_ids(lists, watchlist_id, MediaType::Episode, "tmdb", &parent_id).await {
            Ok(existing) => existing,
            Err(error) => return internal_error(error),
        };
    let items: Vec<_> = items.into_iter().filter(|item| !existing.contains(item.tmdb_id.as_ref())).collect();
    let unchanged = if single {
        Unchanged::Duplicate(ALREADY_IN_WATCHLIST.into())
    } else {
        Unchanged::NoNewItems("No new episodes found for this show".into())
    };
    if items.is_empty() {
        return WatchlistWriteResult::from_count(0, "", unchanged);
    }
    let added = |count| match (single, count) {
        (true, _) => "Added 1 episode to watchlist".into(),
        (false, 1) => "Added 1 new episode to watchlist".into(),
        (false, count) => format!("Added {count} new episodes to watchlist"),
    };
    persist_and_map(lists, watchlist_id, &items, insertion, added, unchanged).await
}
