//! TMDB HTTP and the mapping from provider JSON into search and addition records.
//!
//! The live client reads `TMDB_API_KEY` on each call, matching v1. Tests inject
//! [`FixtureTransport`] so provider HTTP never leaves the process.

mod dto;

use crate::integrations::provider::{ApiKey, BoxFuture, JsonTransport, encode_component};

pub use crate::integrations::provider::ProviderFailure as TmdbFailure;
pub use crate::integrations::provider::{
    FixtureBody, FixtureCall, FixtureRoute, FixtureTransport, LiveTransport,
};

/// Movie or television search, the only TMDB search kinds v1 exposes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TmdbKind {
    Movie,
    Tv,
}

impl TmdbKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Tv => "tv",
        }
    }
}

/// One search hit after image URLs and year are derived.
#[derive(Clone, Debug, PartialEq)]
pub struct TmdbSearchHit {
    pub id: String,
    pub media_type: TmdbKind,
    pub title: String,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub year: Option<String>,
    pub release_date: Option<String>,
    pub rating: Option<f64>,
    pub overview: Option<String>,
}

/// A TMDB search page. `total_pages` is at least 1, matching v1's `|| 1`.
#[derive(Clone, Debug, PartialEq)]
pub struct TmdbSearchPage {
    pub hits: Vec<TmdbSearchHit>,
    pub total_pages: u32,
    pub total_results: u32,
}

/// Canonical movie fields persisted onto a watchlist item.
#[derive(Clone, Debug, PartialEq)]
pub struct TmdbMovie {
    pub title: String,
    pub poster_path: Option<String>,
    pub release_date: Option<String>,
    pub vote_average: Option<f64>,
    pub runtime: i64,
}

/// Show metadata plus every season number TMDB returned, including season 0.
#[derive(Clone, Debug, PartialEq)]
pub struct TmdbShow {
    pub name: Option<String>,
    pub poster_path: Option<String>,
    pub seasons: Vec<i64>,
}

/// One episode from a season payload.
#[derive(Clone, Debug, PartialEq)]
pub struct TmdbEpisode {
    pub id: String,
    pub name: String,
    pub season_number: i64,
    pub episode_number: i64,
    pub still_path: Option<String>,
    pub air_date: Option<String>,
    pub vote_average: f64,
    pub runtime: i64,
}

/// The operations search and addition call. HTTP stays behind this trait.
pub trait TmdbCatalog: Send + Sync {
    fn search<'a>(
        &'a self,
        kind: TmdbKind,
        query: &'a str,
        page: u32,
    ) -> BoxFuture<'a, Result<TmdbSearchPage, TmdbFailure>>;

    fn movie<'a>(&'a self, id: u64) -> BoxFuture<'a, Result<TmdbMovie, TmdbFailure>>;

    fn show<'a>(&'a self, id: u64) -> BoxFuture<'a, Result<TmdbShow, TmdbFailure>>;

    fn season<'a>(
        &'a self,
        id: u64,
        season_number: i64,
    ) -> BoxFuture<'a, Result<Vec<TmdbEpisode>, TmdbFailure>>;
}

/// TMDB client over an injected transport.
#[derive(Clone)]
pub struct TmdbClient<T> {
    transport: T,
    api_key: ApiKey,
}

impl TmdbClient<LiveTransport> {
    /// Live client. The API key is read from the environment on every call.
    pub fn from_env() -> Self {
        Self {
            transport: LiveTransport::bearer(),
            api_key: ApiKey::Environment("TMDB_API_KEY"),
        }
    }
}

impl<T> TmdbClient<T> {
    /// Client that uses a fixed key. `None` or `""` is not configured.
    pub fn with_key(transport: T, api_key: Option<String>) -> Self {
        Self {
            transport,
            api_key: ApiKey::Fixed(api_key),
        }
    }
}

impl<T: JsonTransport> TmdbCatalog for TmdbClient<T> {
    fn search<'a>(
        &'a self,
        kind: TmdbKind,
        query: &'a str,
        page: u32,
    ) -> BoxFuture<'a, Result<TmdbSearchPage, TmdbFailure>> {
        Box::pin(async move {
            let url = search_url(kind, query, page);
            let body = self.get(&url).await?;
            dto::parse_search(body, kind).map_err(|_| TmdbFailure::Unavailable)
        })
    }

    fn movie<'a>(&'a self, id: u64) -> BoxFuture<'a, Result<TmdbMovie, TmdbFailure>> {
        Box::pin(async move {
            let body = self.get(&resource_url(&format!("movie/{id}"))).await?;
            dto::parse_movie(body).map_err(|_| TmdbFailure::Unavailable)
        })
    }

    fn show<'a>(&'a self, id: u64) -> BoxFuture<'a, Result<TmdbShow, TmdbFailure>> {
        Box::pin(async move {
            let body = self.get(&resource_url(&format!("tv/{id}"))).await?;
            dto::parse_show(body).map_err(|_| TmdbFailure::Unavailable)
        })
    }

    fn season<'a>(
        &'a self,
        id: u64,
        season_number: i64,
    ) -> BoxFuture<'a, Result<Vec<TmdbEpisode>, TmdbFailure>> {
        Box::pin(async move {
            let body = self
                .get(&resource_url(&format!("tv/{id}/season/{season_number}")))
                .await?;
            dto::parse_season(body).map_err(|_| TmdbFailure::Unavailable)
        })
    }
}

impl<T: JsonTransport> TmdbClient<T> {
    async fn get(&self, url: &str) -> Result<serde_json::Value, TmdbFailure> {
        let api_key = self.api_key.current()?;
        self.transport.get_json(url, &api_key).await
    }
}

fn search_url(kind: TmdbKind, query: &str, page: u32) -> String {
    let endpoint = match kind {
        TmdbKind::Movie => "search/movie",
        TmdbKind::Tv => "search/tv",
    };
    format!(
        "{}?query={}&page={page}&include_adult=false&language=en-US",
        resource_url(endpoint),
        encode_component(query),
    )
}

fn resource_url(path: &str) -> String {
    format!("https://api.themoviedb.org/3/{path}")
}
