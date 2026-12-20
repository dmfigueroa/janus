use crate::integrations::Providers;
use crate::integrations::comicvine::{
    ComicIssue, ComicvineCatalog, ComicvineFailure, ComicvineIssueDetail, ComicvineSearchPage,
    ComicvineVolume,
};
use crate::integrations::provider::BoxFuture;
use crate::integrations::tmdb::{
    TmdbCatalog, TmdbEpisode, TmdbFailure, TmdbKind, TmdbMovie, TmdbSearchPage, TmdbShow,
};
use std::{collections::HashMap, future::Future, hash::Hash, sync::Arc};
use tokio::sync::Mutex;

type Cache<K, V> = Mutex<HashMap<K, V>>;

pub(super) fn wrap_providers_for_batch(providers: &Providers) -> Providers {
    Providers {
        tmdb: Arc::new(BatchTmdb::new(Arc::clone(&providers.tmdb))),
        rawg: Arc::clone(&providers.rawg),
        google_books: Arc::clone(&providers.google_books),
        comicvine: Arc::new(BatchComicvine::new(Arc::clone(&providers.comicvine))),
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

impl BatchTmdb {
    fn new(inner: Arc<dyn TmdbCatalog>) -> Self {
        Self {
            inner,
            movies: Mutex::default(),
            shows: Mutex::default(),
            seasons: Mutex::default(),
        }
    }
}

impl TmdbCatalog for BatchTmdb {
    fn search<'a>(
        &'a self,
        k: TmdbKind,
        q: &'a str,
        p: u32,
    ) -> BoxFuture<'a, Result<TmdbSearchPage, TmdbFailure>> {
        self.inner.search(k, q, p)
    }
    fn movie<'a>(&'a self, id: u64) -> BoxFuture<'a, Result<TmdbMovie, TmdbFailure>> {
        Box::pin(cached(&self.movies, id, move || self.inner.movie(id)))
    }
    fn show<'a>(&'a self, id: u64) -> BoxFuture<'a, Result<TmdbShow, TmdbFailure>> {
        Box::pin(cached(&self.shows, id, move || self.inner.show(id)))
    }
    fn season<'a>(
        &'a self,
        id: u64,
        s: i64,
    ) -> BoxFuture<'a, Result<Vec<TmdbEpisode>, TmdbFailure>> {
        Box::pin(cached(&self.seasons, (id, s), move || {
            self.inner.season(id, s)
        }))
    }
}

struct BatchComicvine {
    inner: Arc<dyn ComicvineCatalog>,
    volumes: Cache<String, ComicvineVolume>,
    issues: Cache<String, Vec<ComicIssue>>,
    single_issues: Cache<String, ComicvineIssueDetail>,
}

impl BatchComicvine {
    fn new(inner: Arc<dyn ComicvineCatalog>) -> Self {
        Self {
            inner,
            volumes: Mutex::default(),
            issues: Mutex::default(),
            single_issues: Mutex::default(),
        }
    }
}

impl ComicvineCatalog for BatchComicvine {
    fn search<'a>(
        &'a self,
        q: &'a str,
        p: u32,
    ) -> BoxFuture<'a, Result<ComicvineSearchPage, ComicvineFailure>> {
        self.inner.search(q, p)
    }
    fn volume<'a>(
        &'a self,
        id: &'a str,
    ) -> BoxFuture<'a, Result<ComicvineVolume, ComicvineFailure>> {
        Box::pin(cached(&self.volumes, id.to_owned(), || {
            self.inner.volume(id)
        }))
    }
    fn issues<'a>(
        &'a self,
        id: &'a str,
    ) -> BoxFuture<'a, Result<Vec<ComicIssue>, ComicvineFailure>> {
        Box::pin(cached(&self.issues, id.to_owned(), || {
            self.inner.issues(id)
        }))
    }
    fn issue<'a>(
        &'a self,
        id: &'a str,
    ) -> BoxFuture<'a, Result<ComicvineIssueDetail, ComicvineFailure>> {
        Box::pin(cached(&self.single_issues, id.to_owned(), || {
            self.inner.issue(id)
        }))
    }
}
