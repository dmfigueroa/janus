//! Per-batch in-memory provider cache so repeated lookups within one MCP batch
//! (e.g. multiple episodes of the same show) reuse upstream responses.

use crate::integrations::Providers;
use crate::integrations::comicvine::{
    ComicIssue, ComicvineCatalog, ComicvineFailure, ComicvineIssueDetail, ComicvineSearchPage,
    ComicvineVolume,
};
use crate::integrations::provider::BoxFuture;
use crate::integrations::tmdb::{
    TmdbCatalog, TmdbEpisode, TmdbFailure, TmdbKind, TmdbMovie, TmdbSearchPage, TmdbShow,
};
use std::collections::HashMap;
use std::future::Future;
use std::hash::Hash;
use std::sync::Arc;
use tokio::sync::Mutex;

pub(super) fn wrap_providers_for_batch(providers: &Providers) -> Providers {
    Providers {
        tmdb: Arc::new(BatchTmdbCatalog::new(Arc::clone(&providers.tmdb))),
        rawg: Arc::clone(&providers.rawg),
        google_books: Arc::clone(&providers.google_books),
        comicvine: Arc::new(BatchComicvineCatalog::new(Arc::clone(&providers.comicvine))),
    }
}

async fn cached_get<K, V, E, Fut>(
    cache: &Mutex<HashMap<K, V>>,
    key: K,
    fetch: impl FnOnce() -> Fut,
) -> Result<V, E>
where
    K: Eq + Hash,
    V: Clone,
    Fut: Future<Output = Result<V, E>>,
{
    if let Some(cached) = cache.lock().await.get(&key).cloned() {
        return Ok(cached);
    }
    let value = fetch().await?;
    cache.lock().await.insert(key, value.clone());
    Ok(value)
}

struct BatchTmdbCatalog {
    inner: Arc<dyn TmdbCatalog>,
    movies: Mutex<HashMap<u64, TmdbMovie>>,
    shows: Mutex<HashMap<u64, TmdbShow>>,
    seasons: Mutex<HashMap<(u64, i64), Vec<TmdbEpisode>>>,
}

impl BatchTmdbCatalog {
    fn new(inner: Arc<dyn TmdbCatalog>) -> Self {
        Self {
            inner,
            movies: Mutex::new(HashMap::new()),
            shows: Mutex::new(HashMap::new()),
            seasons: Mutex::new(HashMap::new()),
        }
    }
}

impl TmdbCatalog for BatchTmdbCatalog {
    fn search<'a>(
        &'a self,
        kind: TmdbKind,
        query: &'a str,
        page: u32,
    ) -> BoxFuture<'a, Result<TmdbSearchPage, TmdbFailure>> {
        self.inner.search(kind, query, page)
    }

    fn movie<'a>(&'a self, id: u64) -> BoxFuture<'a, Result<TmdbMovie, TmdbFailure>> {
        Box::pin(cached_get(&self.movies, id, move || self.inner.movie(id)))
    }

    fn show<'a>(&'a self, id: u64) -> BoxFuture<'a, Result<TmdbShow, TmdbFailure>> {
        Box::pin(cached_get(&self.shows, id, move || self.inner.show(id)))
    }

    fn season<'a>(
        &'a self,
        id: u64,
        season_number: i64,
    ) -> BoxFuture<'a, Result<Vec<TmdbEpisode>, TmdbFailure>> {
        Box::pin(cached_get(&self.seasons, (id, season_number), move || {
            self.inner.season(id, season_number)
        }))
    }
}

struct BatchComicvineCatalog {
    inner: Arc<dyn ComicvineCatalog>,
    volumes: Mutex<HashMap<String, ComicvineVolume>>,
    issues: Mutex<HashMap<String, Vec<ComicIssue>>>,
    single_issues: Mutex<HashMap<String, ComicvineIssueDetail>>,
}

impl BatchComicvineCatalog {
    fn new(inner: Arc<dyn ComicvineCatalog>) -> Self {
        Self {
            inner,
            volumes: Mutex::new(HashMap::new()),
            issues: Mutex::new(HashMap::new()),
            single_issues: Mutex::new(HashMap::new()),
        }
    }
}

impl ComicvineCatalog for BatchComicvineCatalog {
    fn search<'a>(
        &'a self,
        query: &'a str,
        page: u32,
    ) -> BoxFuture<'a, Result<ComicvineSearchPage, ComicvineFailure>> {
        self.inner.search(query, page)
    }

    fn volume<'a>(
        &'a self,
        volume_id: &'a str,
    ) -> BoxFuture<'a, Result<ComicvineVolume, ComicvineFailure>> {
        Box::pin(cached_get(&self.volumes, volume_id.to_owned(), || {
            self.inner.volume(volume_id)
        }))
    }

    fn issues<'a>(
        &'a self,
        volume_id: &'a str,
    ) -> BoxFuture<'a, Result<Vec<ComicIssue>, ComicvineFailure>> {
        Box::pin(cached_get(&self.issues, volume_id.to_owned(), || {
            self.inner.issues(volume_id)
        }))
    }

    fn issue<'a>(
        &'a self,
        issue_id: &'a str,
    ) -> BoxFuture<'a, Result<ComicvineIssueDetail, ComicvineFailure>> {
        Box::pin(cached_get(&self.single_issues, issue_id.to_owned(), || {
            self.inner.issue(issue_id)
        }))
    }
}
