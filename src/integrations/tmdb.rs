use crate::integrations::provider::{
    ApiKey, BoxFuture, JsonTransport, blank, define_provider_client, encode_component, first_text,
    year_of,
};
use serde::Deserialize;

pub use crate::integrations::provider::ProviderFailure as TmdbFailure;
pub use crate::integrations::provider::{
    FixtureBody, FixtureCall, FixtureRoute, FixtureTransport, LiveTransport,
};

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

#[derive(Clone, Debug, PartialEq)]
pub struct TmdbSearchPage {
    pub hits: Vec<TmdbSearchHit>,
    pub total_pages: u32,
    pub total_results: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TmdbMovie {
    pub title: String,
    pub poster_path: Option<String>,
    pub release_date: Option<String>,
    pub vote_average: Option<f64>,
    pub runtime: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TmdbShow {
    pub name: Option<String>,
    pub poster_path: Option<String>,
    pub seasons: Vec<i64>,
}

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

define_provider_client!(
    TmdbClient,
    LiveTransport::bearer(),
    ApiKey::Environment("TMDB_API_KEY")
);

impl<T: JsonTransport> TmdbCatalog for TmdbClient<T> {
    fn search<'a>(
        &'a self,
        kind: TmdbKind,
        query: &'a str,
        page: u32,
    ) -> BoxFuture<'a, Result<TmdbSearchPage, TmdbFailure>> {
        Box::pin(async move {
            let endpoint = match kind {
                TmdbKind::Movie => "search/movie",
                TmdbKind::Tv => "search/tv",
            };
            let url = format!(
                "https://api.themoviedb.org/3/{endpoint}?query={}&page={page}&include_adult=false&language=en-US",
                encode_component(query)
            );
            let body: SearchBody = serde_json::from_value(self.get(&url).await?)
                .map_err(|_| TmdbFailure::Unavailable)?;
            Ok(TmdbSearchPage {
                hits: body
                    .results
                    .into_iter()
                    .map(|hit| map_hit(hit, kind))
                    .collect(),
                total_pages: body.total_pages.filter(|pages| *pages > 0).unwrap_or(1),
                total_results: body.total_results.unwrap_or(0),
            })
        })
    }

    fn movie<'a>(&'a self, id: u64) -> BoxFuture<'a, Result<TmdbMovie, TmdbFailure>> {
        Box::pin(async move {
            let raw = self
                .get(&format!("https://api.themoviedb.org/3/movie/{id}"))
                .await?;
            if raw.get("poster_path").is_none() {
                return Err(TmdbFailure::Unavailable);
            }
            let body: MovieBody =
                serde_json::from_value(raw).map_err(|_| TmdbFailure::Unavailable)?;
            Ok(TmdbMovie {
                title: first_text(body.title, body.name).unwrap_or_else(|| "Unknown".into()),
                poster_path: blank(body.poster_path),
                release_date: blank(body.release_date),
                vote_average: body.vote_average,
                runtime: body.runtime.filter(|value| *value != 0).unwrap_or(0),
            })
        })
    }

    fn show<'a>(&'a self, id: u64) -> BoxFuture<'a, Result<TmdbShow, TmdbFailure>> {
        Box::pin(async move {
            let body: ShowBody = serde_json::from_value(
                self.get(&format!("https://api.themoviedb.org/3/tv/{id}"))
                    .await?,
            )
            .map_err(|_| TmdbFailure::Unavailable)?;
            Ok(TmdbShow {
                name: blank(body.name),
                poster_path: blank(body.poster_path),
                seasons: body
                    .seasons
                    .into_iter()
                    .map(|season| season.season_number)
                    .collect(),
            })
        })
    }

    fn season<'a>(
        &'a self,
        id: u64,
        season_number: i64,
    ) -> BoxFuture<'a, Result<Vec<TmdbEpisode>, TmdbFailure>> {
        Box::pin(async move {
            let body: SeasonBody = serde_json::from_value(
                self.get(&format!(
                    "https://api.themoviedb.org/3/tv/{id}/season/{season_number}"
                ))
                .await?,
            )
            .map_err(|_| TmdbFailure::Unavailable)?;
            Ok(body
                .episodes
                .into_iter()
                .map(|ep| TmdbEpisode {
                    id: ep.id.to_string(),
                    name: ep.name,
                    season_number: ep.season_number,
                    episode_number: ep.episode_number,
                    still_path: blank(ep.still_path),
                    air_date: blank(ep.air_date),
                    vote_average: ep.vote_average,
                    runtime: ep.runtime.filter(|value| *value != 0).unwrap_or(0),
                })
                .collect())
        })
    }
}

fn map_hit(hit: SearchHit, requested: TmdbKind) -> TmdbSearchHit {
    let release_date = blank(hit.release_date.or(hit.first_air_date));
    let image =
        |path, size| blank(path).map(|path| format!("https://image.tmdb.org/t/p/{size}{path}"));
    TmdbSearchHit {
        id: hit.id.to_string(),
        media_type: match hit.media_type.as_deref() {
            Some("movie") => TmdbKind::Movie,
            Some("tv") => TmdbKind::Tv,
            _ => requested,
        },
        title: first_text(hit.title, hit.name).unwrap_or_else(|| "Untitled".into()),
        poster: image(hit.poster_path, "w500"),
        backdrop: image(hit.backdrop_path, "w1280"),
        year: year_of(release_date.as_deref()),
        release_date,
        rating: hit.vote_average,
        overview: hit.overview,
    }
}

#[derive(Deserialize)]
struct SearchBody {
    results: Vec<SearchHit>,
    total_pages: Option<u32>,
    total_results: Option<u32>,
}

#[derive(Deserialize)]
struct SearchHit {
    id: i64,
    media_type: Option<String>,
    title: Option<String>,
    name: Option<String>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    release_date: Option<String>,
    first_air_date: Option<String>,
    vote_average: Option<f64>,
    overview: Option<String>,
}

#[derive(Deserialize)]
struct MovieBody {
    title: Option<String>,
    name: Option<String>,
    poster_path: Option<String>,
    release_date: Option<String>,
    vote_average: Option<f64>,
    runtime: Option<i64>,
}

#[derive(Deserialize)]
struct ShowBody {
    name: Option<String>,
    poster_path: Option<String>,
    seasons: Vec<SeasonRef>,
}

#[derive(Deserialize)]
struct SeasonRef {
    season_number: i64,
}

#[derive(Deserialize)]
struct SeasonBody {
    episodes: Vec<EpisodeBody>,
}

#[derive(Deserialize)]
struct EpisodeBody {
    id: i64,
    name: String,
    season_number: i64,
    episode_number: i64,
    still_path: Option<String>,
    air_date: Option<String>,
    vote_average: f64,
    runtime: Option<i64>,
}
