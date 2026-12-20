use super::{McpCallError, common::*};
use crate::features::search::{MediaSearchOutcome, SearchableMediaType, UnifiedMedia, search_media};
use crate::features::watchlists::{
    ItemTitle, ReleaseDate, Watchlists,
    addition::{
        ComicParent, CustomItemAddition, CustomItemKind, CustomMediaType, InsertionIntent, MediaAddition,
        WatchlistWriteResult, WriteFailure, add_custom_item, add_provider_media,
    },
};
use crate::integrations::{
    Providers,
    comicvine::{
        self, ComicIssue, ComicvineCatalog, ComicvineFailure, ComicvineIssueDetail, ComicvineSearchPage,
        ComicvineVolume,
    },
    google_books,
    provider::BoxFuture,
    rawg,
    tmdb::{TmdbCatalog, TmdbEpisode, TmdbFailure, TmdbKind, TmdbMovie, TmdbSearchPage, TmdbShow},
};
use rmcp::model::Tool;
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    future::Future,
    hash::Hash,
    sync::{Arc, LazyLock},
};
use tokio::sync::Mutex;

const PROVIDERS: &[&str] = &["tmdb", "rawg", "google_books", "comicvine", "anilist"];
const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

#[derive(Clone, Copy)]
pub(super) enum MediaTool {
    Search,
    Add,
    AddCustom,
}

static TOOLS: LazyLock<[(MediaTool, Tool); 3]> = LazyLock::new(|| {
    let provider = enm(PROVIDERS);
    let search_media_t = enm(&["movie", "tv", "game", "book", "comic", "anime", "manga"]);
    let custom_media_t = enm(&["movie", "tv", "episode", "book", "game", "comic"]);
    let pos_enum = enm(&["beginning", "end", "before", "after"]);
    let hit = json!({"type": "object", "properties": {"provider": provider, "providerId": s(), "mediaType": search_media_t, "title": s(), "releaseDate": s(), "year": s(), "overview": s(), "posterImage": ns()}, "required": ["provider", "providerId", "mediaType", "title", "posterImage"]});
    let search = build_tool(
        "search_media",
        "Search supported media providers",
        "Search TMDB for movies and TV, RAWG for games, Google Books for books, ComicVine for comics, or AniList for anime and manga. Anime and manga search remains unavailable while Janus reviews provider data quality.",
        obj(
            json!({"query": s(), "mediaType": search_media_t, "page": {"type": "integer", "minimum": 1, "maximum": 100, "default": 1}}),
            Some(json!(["query", "mediaType"])),
        ),
        output(
            json!({"success": b(), "code": s(), "message": s(), "results": arr(hit), "page": n(), "totalPages": n(), "totalResults": n()}),
            Some(json!(["success"])),
        ),
        ann(true, false, None),
    );
    let add = build_tool(
        "add_media_to_watchlists",
        "Add provider-backed media to watchlists",
        "Add TMDB movies, TV, or individual episodes; RAWG games; Google Books books; or ComicVine volumes or individual issues by provider ID. Janus fetches canonical provider metadata before persisting each addition. TMDB episode additions require their parent show ID. A ComicVine item copied from read tool results (mediaType \"comic\" with its parent volume) adds that single issue; a \"comic\" addition without a parent adds the whole volume. Anime and manga additions remain unavailable. TV additions expand into episodes, and ComicVine volume additions expand into issues, so they are consequential bulk actions requiring confirmation. Each requested addition is processed independently in input order and returns an ordered result.",
        batch_in(
            "additions",
            json!({"type": "object", "properties": {"watchlistId": n(), "provider": provider, "providerId": s(), "mediaType": enm(&["movie", "tv", "episode", "game", "book", "comic", "comic_issue", "anime", "manga"]), "parent": {"type": "object", "properties": {"providerId": s(), "title": s()}}, "insertionPosition": pos_enum, "referenceItemId": pos()}}),
        ),
        batch_out(&[
            ("watchlistId", n()),
            ("provider", provider),
            ("providerId", s()),
            (
                "affectedCount",
                json!({"type": "integer", "minimum": 0, "description": "Number of items added when known, including 0 when an unexpected failure prevents the addition."}),
            ),
        ]),
        ann(false, false, Some(false)),
    );
    let custom = build_tool(
        "add_custom_items_to_watchlists",
        "Add custom watchlist items without a provider source",
        "Add one or more manually described items (movie, episode, TV, book, game, or comic) to watchlists without a provider ID. Janus stores supplied metadata directly and does not fetch canonical metadata. Custom episodes require a series title and episode label. Custom TV items are rejected because TV shows must come from TMDB so Janus can expand them into episodes. Custom-ordered destinations require an explicit insertion position. Each requested addition is processed independently and returns an ordered result.",
        batch_in(
            "items",
            json!({"type": "object", "properties": {"watchlistId": n(), "title": s(), "mediaType": custom_media_t, "year": s(), "releaseDate": s(), "parentTitle": s(), "episode": s(), "insertionPosition": pos_enum, "referenceItemId": pos()}}),
        ),
        batch_out(&[
            ("watchlistId", n()),
            ("mediaType", custom_media_t),
            (
                "affectedCount",
                json!({"type": "integer", "minimum": 0, "description": "Number of items added when known; omitted when an unexpected failure leaves the count unknown."}),
            ),
        ]),
        ann(false, false, Some(false)),
    );
    [(MediaTool::Search, search), (MediaTool::Add, add), (MediaTool::AddCustom, custom)]
});

pub(super) fn tools() -> &'static [(MediaTool, Tool)] {
    &*TOOLS
}
pub fn tool(name: &str) -> Option<Tool> {
    tools().iter().find(|(_, tool)| tool.name == name).map(|(_, tool)| tool.clone())
}

pub(super) async fn call_search(providers: &Providers, arguments: Map<String, Value>) -> Result<Value, McpCallError> {
    let query =
        arguments.get("query").and_then(Value::as_str).ok_or_else(|| McpCallError::Failure("Invalid query.".into()))?;
    let media_type = arguments
        .get("mediaType")
        .and_then(Value::as_str)
        .and_then(SearchableMediaType::parse)
        .ok_or_else(|| McpCallError::Failure("Invalid mediaType.".into()))?;
    let page = match arguments.get("page") {
        None => 1,
        Some(value) => value
            .as_i64()
            .filter(|page| (1..=100).contains(page))
            .ok_or_else(|| McpCallError::Failure("Invalid page.".into()))?,
    };
    Ok(match search_media(providers, query, media_type, page).await {
        MediaSearchOutcome::Results { results, page, total_pages, total_results } => json!({
            "success": true, "results": results.into_iter().map(hit_json).collect::<Vec<_>>(),
            "page": page, "totalPages": total_pages, "totalResults": total_results,
        }),
        rejected => json!({"success": false, "code": rejected.status(), "message": rejected.message().unwrap_or("")}),
    })
}

fn hit_json(hit: UnifiedMedia) -> Value {
    let mut value = json!({"provider": hit.provider.as_str(), "providerId": hit.id, "mediaType": hit.media_type.as_str(), "title": hit.title, "posterImage": hit.poster});
    for (key, field) in [("releaseDate", hit.release_date), ("year", hit.year), ("overview", hit.overview)] {
        if let Some(text) = field {
            value[key] = Value::String(text);
        }
    }
    value
}

pub(super) async fn call_add(
    lists: &Watchlists,
    providers: &Providers,
    arguments: Map<String, Value>,
) -> Result<Value, McpCallError> {
    let additions = non_empty_array(&arguments, "additions", "additions must be a non-empty array")?;
    if additions.iter().any(|entry| !entry.is_object()) {
        return Err(McpCallError::InvalidRequest("Invalid media addition input".into()));
    }
    let cached = (additions.len() > 1).then(|| wrap_providers_for_batch(providers));
    let active = cached.as_ref().unwrap_or(providers);
    let mut results = Vec::with_capacity(additions.len());
    for (index, entry) in additions.iter().enumerate() {
        let outcome = match entry.as_object().map(parse_addition) {
            Some(Ok(addition)) => add_provider_media(lists, active, &addition).await,
            Some(Err(msg)) => WatchlistWriteResult::failed(WriteFailure::ValidationError, msg),
            None => WatchlistWriteResult::failed(WriteFailure::ValidationError, "Invalid media addition."),
        };
        let mut row = write_row(index, &outcome);
        if let Some(obj) = entry.as_object() {
            if let Some(id) = obj.get("watchlistId").and_then(Value::as_i64).filter(|id| *id > 0) {
                row["watchlistId"] = json!(id);
            }
            if let Some(provider) =
                obj.get("provider").and_then(Value::as_str).filter(|provider| PROVIDERS.contains(provider))
            {
                row["provider"] = json!(provider);
            }
            if let Some(provider_id) = obj.get("providerId").and_then(Value::as_str) {
                row["providerId"] = json!(provider_id);
            }
        }
        results.push(row);
    }
    Ok(json!({"results": results}))
}

pub(super) async fn call_add_custom(lists: &Watchlists, arguments: Map<String, Value>) -> Result<Value, McpCallError> {
    let items = non_empty_array(&arguments, "items", "items must be a non-empty array")?;
    let mut results = Vec::with_capacity(items.len());
    for (index, entry) in items.iter().enumerate() {
        let outcome = match entry.as_object().map(parse_custom_addition) {
            Some(Ok(addition)) => add_custom_item(lists, &addition).await,
            Some(Err(msg)) => WatchlistWriteResult::failed(WriteFailure::ValidationError, msg),
            None => WatchlistWriteResult::failed(WriteFailure::ValidationError, "Invalid custom item addition."),
        };
        results.push(if matches!(outcome, WatchlistWriteResult::Failed { code: WriteFailure::InternalError, .. }) {
            internal_row(index)
        } else {
            let mut row = write_row(index, &outcome);
            if let Some(obj) = entry.as_object() {
                if let Some(id) = obj.get("watchlistId").filter(|value| value.is_number()) {
                    row["watchlistId"] = id.clone();
                }
                if let Some(media) = obj.get("mediaType").and_then(Value::as_str).and_then(CustomMediaType::parse) {
                    row["mediaType"] = json!(media.as_str());
                }
            }
            row
        });
    }
    Ok(json!({"results": results}))
}

fn write_row(index: usize, outcome: &WatchlistWriteResult) -> Value {
    let mut row = batch_row(index, outcome.success(), outcome.code(), outcome.message());
    row["affectedCount"] = json!(outcome.affected_count());
    row
}

pub fn parse_addition(entry: &Map<String, Value>) -> Result<MediaAddition, String> {
    let invalid = "Invalid media addition.";
    let watchlist_id = entry.get("watchlistId").and_then(Value::as_i64).filter(|id| *id > 0).ok_or(invalid)?;
    let provider = entry.get("provider").and_then(Value::as_str).ok_or(invalid)?;
    let provider_id = entry.get("providerId").and_then(Value::as_str).ok_or(invalid)?;
    let media_type = entry.get("mediaType").and_then(Value::as_str).ok_or(invalid)?;
    // Checked after provider ids so a bad id fails before a bad anchor.
    let insertion = parse_insertion(entry, "insertionPosition", true, invalid, false);
    match (provider, media_type) {
        ("tmdb", "movie") => {
            Ok(MediaAddition::Movie { watchlist_id, tmdb_id: tmdb_numeric_id(provider_id)?, insertion: insertion? })
        }
        ("tmdb", "tv") => Ok(MediaAddition::Television {
            watchlist_id,
            show_id: tmdb_numeric_id(provider_id)?,
            title: String::new(),
            insertion: insertion?,
        }),
        ("tmdb", "episode") => {
            let (show_id, show_title) = parent_show(entry)?;
            Ok(MediaAddition::Episode {
                watchlist_id,
                episode_id: tmdb_numeric_id(provider_id)?,
                show_id,
                show_title,
                insertion: insertion?,
            })
        }
        ("rawg", "game") => Ok(MediaAddition::Game {
            watchlist_id,
            rawg_id: rawg::validate_id(provider_id)?.to_owned(),
            insertion: insertion?,
        }),
        ("google_books", "book") => Ok(MediaAddition::Book {
            watchlist_id,
            google_books_id: google_books::validate_id(provider_id)?.to_owned(),
            insertion: insertion?,
        }),
        ("comicvine", "comic" | "comic_issue") => parse_comic(entry, watchlist_id, provider_id, media_type, insertion),
        ("anilist", "anime" | "manga") => {
            if provider_id.trim().is_empty() {
                return Err("Provider ID is required.".into());
            }
            Ok(MediaAddition::Deprecated { watchlist_id, insertion: insertion? })
        }
        _ => Err(invalid.into()),
    }
}

fn parse_comic(
    entry: &Map<String, Value>,
    watchlist_id: i64,
    provider_id: &str,
    media_type: &str,
    insertion: Result<Option<InsertionIntent>, String>,
) -> Result<MediaAddition, String> {
    let id = comicvine::validate_id(provider_id)?.to_owned();
    let opt = |map: &Map<String, Value>, key| -> Result<Option<String>, String> {
        match map.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(value)) => Ok((!value.trim().is_empty()).then(|| value.trim().to_owned())),
            Some(_) => Err("Invalid media addition.".into()),
        }
    };
    let parent = match entry.get("parent") {
        None | Some(Value::Null) => None,
        Some(Value::Object(parent)) => {
            Some(ComicParent { provider_id: opt(parent, "providerId")?, title: opt(parent, "title")? })
        }
        Some(_) => return Err("Invalid media addition.".into()),
    };
    if media_type == "comic" && parent.as_ref().is_none_or(|parent| parent.provider_id.is_none()) {
        Ok(MediaAddition::ComicVolume { watchlist_id, volume_id: id, title: String::new(), insertion: insertion? })
    } else {
        Ok(MediaAddition::ComicIssue { watchlist_id, issue_id: id, parent, insertion: insertion? })
    }
}

fn tmdb_numeric_id(provider_id: &str) -> Result<u64, String> {
    if provider_id.is_empty() || !provider_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("Provider ID must be a TMDB numeric ID.".into());
    }
    provider_id.parse().map_err(|_| "Provider ID must be a TMDB numeric ID.".to_owned())
}

fn parent_show(entry: &Map<String, Value>) -> Result<(u64, Option<String>), String> {
    let parent = entry.get("parent").and_then(Value::as_object);
    let provider_id = parent
        .and_then(|parent| parent.get("providerId"))
        .and_then(Value::as_str)
        .ok_or("Parent provider ID must be a TMDB numeric ID.")?;
    let trimmed = provider_id.trim();
    let numeric = trimmed.strip_prefix("tmdb:").unwrap_or(trimmed);
    if numeric.is_empty() || !numeric.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("Parent provider ID must be a TMDB numeric ID.".into());
    }
    let show_id = numeric
        .parse::<u64>()
        .ok()
        .filter(|&id| id > 0 && id <= MAX_SAFE_INTEGER)
        .ok_or("Parent provider ID must be a positive safe integer.")?;
    let title = parent
        .and_then(|parent| parent.get("title"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(str::to_owned);
    Ok((show_id, title))
}

pub fn parse_custom_addition(entry: &Map<String, Value>) -> Result<CustomItemAddition, String> {
    let invalid = "Invalid custom item addition.";
    let watchlist_id = entry.get("watchlistId").and_then(Value::as_i64).filter(|id| *id > 0).ok_or(invalid)?;
    let title = ItemTitle::parse(entry.get("title").and_then(Value::as_str).ok_or(invalid)?)
        .map_err(|error| error.message().to_owned())?;
    let media_type = entry.get("mediaType").and_then(Value::as_str).and_then(CustomMediaType::parse).ok_or(invalid)?;
    let date = |key| {
        entry
            .get(key)
            .map(|value| ReleaseDate::parse(value.as_str().ok_or(invalid)?).map_err(|error| error.message().to_owned()))
            .transpose()
    };
    let non_empty = |key, empty: &str| {
        entry
            .get(key)
            .map(|value| {
                let trimmed = value.as_str().ok_or_else(|| invalid.to_owned())?.trim();
                if trimmed.is_empty() { Err(empty.to_owned()) } else { Ok(trimmed.to_owned()) }
            })
            .transpose()
    };
    let (year, release_date) = (date("year")?, date("releaseDate")?);
    let (parent_title, episode) =
        (non_empty("parentTitle", "Series title is required.")?, non_empty("episode", "Episode label is required.")?);
    let insertion = parse_insertion(entry, "insertionPosition", false, invalid, false)?;
    let kind = match media_type {
        CustomMediaType::Movie => CustomItemKind::Movie,
        CustomMediaType::Book => CustomItemKind::Book,
        CustomMediaType::Game => CustomItemKind::Game,
        CustomMediaType::Comic => CustomItemKind::Comic,
        CustomMediaType::Tv => CustomItemKind::UnsupportedTelevision,
        CustomMediaType::Episode => CustomItemKind::Episode {
            parent_title: parent_title.ok_or("Series title is required.")?,
            episode: episode.ok_or("Episode label is required.")?,
        },
    };
    Ok(CustomItemAddition { watchlist_id, title, kind, release_date: release_date.or(year), draft_id: None, insertion })
}

type Cache<K, V> = Mutex<HashMap<K, V>>;
fn wrap_providers_for_batch(providers: &Providers) -> Providers {
    Providers {
        tmdb: Arc::new(BatchTmdb {
            inner: Arc::clone(&providers.tmdb),
            movies: Mutex::default(),
            shows: Mutex::default(),
            seasons: Mutex::default(),
        }),
        rawg: Arc::clone(&providers.rawg),
        google_books: Arc::clone(&providers.google_books),
        comicvine: Arc::new(BatchComicvine {
            inner: Arc::clone(&providers.comicvine),
            volumes: Mutex::default(),
            issues: Mutex::default(),
            single_issues: Mutex::default(),
        }),
    }
}
async fn cached<K: Eq + Hash, V: Clone, E, F: Future<Output = Result<V, E>>>(
    cache: &Cache<K, V>,
    key: K,
    fetch: impl FnOnce() -> F,
) -> Result<V, E> {
    if let Some(hit) = cache.lock().await.get(&key).cloned() {
        return Ok(hit);
    }
    let value = fetch().await?;
    cache.lock().await.insert(key, value.clone());
    Ok(value)
}

struct BatchTmdb {
    inner: Arc<dyn TmdbCatalog>,
    movies: Cache<u64, TmdbMovie>,
    shows: Cache<u64, TmdbShow>,
    seasons: Cache<(u64, i64), Vec<TmdbEpisode>>,
}
impl TmdbCatalog for BatchTmdb {
    fn search<'a>(
        &'a self,
        kind: TmdbKind,
        query: &'a str,
        page: u32,
    ) -> BoxFuture<'a, Result<TmdbSearchPage, TmdbFailure>> {
        self.inner.search(kind, query, page)
    }
    fn movie<'a>(&'a self, id: u64) -> BoxFuture<'a, Result<TmdbMovie, TmdbFailure>> {
        Box::pin(cached(&self.movies, id, move || self.inner.movie(id)))
    }
    fn show<'a>(&'a self, id: u64) -> BoxFuture<'a, Result<TmdbShow, TmdbFailure>> {
        Box::pin(cached(&self.shows, id, move || self.inner.show(id)))
    }
    fn season<'a>(&'a self, id: u64, season: i64) -> BoxFuture<'a, Result<Vec<TmdbEpisode>, TmdbFailure>> {
        Box::pin(cached(&self.seasons, (id, season), move || self.inner.season(id, season)))
    }
}
struct BatchComicvine {
    inner: Arc<dyn ComicvineCatalog>,
    volumes: Cache<String, ComicvineVolume>,
    issues: Cache<String, Vec<ComicIssue>>,
    single_issues: Cache<String, ComicvineIssueDetail>,
}
impl ComicvineCatalog for BatchComicvine {
    fn search<'a>(&'a self, query: &'a str, page: u32) -> BoxFuture<'a, Result<ComicvineSearchPage, ComicvineFailure>> {
        self.inner.search(query, page)
    }
    fn volume<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<ComicvineVolume, ComicvineFailure>> {
        Box::pin(cached(&self.volumes, id.to_owned(), || self.inner.volume(id)))
    }
    fn issues<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<Vec<ComicIssue>, ComicvineFailure>> {
        Box::pin(cached(&self.issues, id.to_owned(), || self.inner.issues(id)))
    }
    fn issue<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<ComicvineIssueDetail, ComicvineFailure>> {
        Box::pin(cached(&self.single_issues, id.to_owned(), || self.inner.issue(id)))
    }
}
