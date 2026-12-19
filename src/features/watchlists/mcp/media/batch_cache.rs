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
        Box::pin(async move {
            if let Some(cached) = self.movies.lock().await.get(&id).cloned() {
                return Ok(cached);
            }
            let movie = self.inner.movie(id).await?;
            self.movies.lock().await.insert(id, movie.clone());
            Ok(movie)
        })
    }

    fn show<'a>(&'a self, id: u64) -> BoxFuture<'a, Result<TmdbShow, TmdbFailure>> {
        Box::pin(async move {
            if let Some(cached) = self.shows.lock().await.get(&id).cloned() {
                return Ok(cached);
            }
            let show = self.inner.show(id).await?;
            self.shows.lock().await.insert(id, show.clone());
            Ok(show)
        })
    }

    fn season<'a>(
        &'a self,
        id: u64,
        season_number: i64,
    ) -> BoxFuture<'a, Result<Vec<TmdbEpisode>, TmdbFailure>> {
        Box::pin(async move {
            if let Some(cached) = self.seasons.lock().await.get(&(id, season_number)).cloned() {
                return Ok(cached);
            }
            let episodes = self.inner.season(id, season_number).await?;
            self.seasons
                .lock()
                .await
                .insert((id, season_number), episodes.clone());
            Ok(episodes)
        })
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
        Box::pin(async move {
            if let Some(cached) = self.volumes.lock().await.get(volume_id).cloned() {
                return Ok(cached);
            }
            let volume = self.inner.volume(volume_id).await?;
            self.volumes
                .lock()
                .await
                .insert(volume_id.to_owned(), volume.clone());
            Ok(volume)
        })
    }

    fn issues<'a>(
        &'a self,
        volume_id: &'a str,
    ) -> BoxFuture<'a, Result<Vec<ComicIssue>, ComicvineFailure>> {
        Box::pin(async move {
            if let Some(cached) = self.issues.lock().await.get(volume_id).cloned() {
                return Ok(cached);
            }
            let issues = self.inner.issues(volume_id).await?;
            self.issues
                .lock()
                .await
                .insert(volume_id.to_owned(), issues.clone());
            Ok(issues)
        })
    }

    fn issue<'a>(
        &'a self,
        issue_id: &'a str,
    ) -> BoxFuture<'a, Result<ComicvineIssueDetail, ComicvineFailure>> {
        Box::pin(async move {
            if let Some(cached) = self.single_issues.lock().await.get(issue_id).cloned() {
                return Ok(cached);
            }
            let detail = self.inner.issue(issue_id).await?;
            self.single_issues
                .lock()
                .await
                .insert(issue_id.to_owned(), detail.clone());
            Ok(detail)
        })
    }
}
