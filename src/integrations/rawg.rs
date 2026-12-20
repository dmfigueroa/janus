use crate::integrations::provider::{
    ApiKey, BoxFuture, JsonTransport, blank, define_provider_client, encode_component,
    scale_rating, validate_positive_decimal, year_of,
};
use serde::Deserialize;

pub use crate::integrations::provider::ProviderFailure as RawgFailure;
pub use crate::integrations::provider::{
    FixtureBody, FixtureCall, FixtureRoute, FixtureTransport, LiveTransport,
};

pub const PROVIDER_ID_REQUIRED: &str = "Provider ID is required.";
pub const GAME_ID_DECIMAL_MESSAGE: &str = "Provider ID must be a positive decimal integer.";
pub const GAME_ID_SAFE_MESSAGE: &str = "Provider ID must be a safe integer.";

#[derive(Clone, Debug, PartialEq)]
pub struct RawgSearchPage {
    pub hits: Vec<RawgGame>,
    pub total_results: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RawgGame {
    pub id: String,
    pub title: String,
    pub poster: Option<String>,
    pub year: Option<String>,
    pub release_date: Option<String>,
    pub rating: Option<f64>,
    pub overview: Option<String>,
}

pub trait RawgCatalog: Send + Sync {
    fn search<'a>(
        &'a self,
        query: &'a str,
        page: u32,
    ) -> BoxFuture<'a, Result<RawgSearchPage, RawgFailure>>;
    fn game<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<RawgGame, RawgFailure>>;
}

define_provider_client!(
    RawgClient,
    LiveTransport::query("key"),
    ApiKey::Environment("RAWG_API_KEY")
);

impl<T: JsonTransport> RawgCatalog for RawgClient<T> {
    fn search<'a>(
        &'a self,
        query: &'a str,
        page: u32,
    ) -> BoxFuture<'a, Result<RawgSearchPage, RawgFailure>> {
        Box::pin(async move {
            let url = format!(
                "https://api.rawg.io/api/games?search={}&page={page}&page_size=20",
                encode_component(query)
            );
            let body: SearchBody = serde_json::from_value(self.get(&url).await?)
                .map_err(|_| RawgFailure::Unavailable)?;
            Ok(RawgSearchPage {
                hits: body.results.into_iter().map(Into::into).collect(),
                total_results: body.count.unwrap_or(0),
            })
        })
    }

    fn game<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<RawgGame, RawgFailure>> {
        Box::pin(async move {
            let id = validate_id(id).map_err(|_| RawgFailure::Unavailable)?;
            let game: GameBody = serde_json::from_value(
                self.get(&format!("https://api.rawg.io/api/games/{id}"))
                    .await?,
            )
            .map_err(|_| RawgFailure::Unavailable)?;
            Ok(game.into())
        })
    }
}

pub fn validate_id(value: &str) -> Result<&str, &'static str> {
    validate_positive_decimal(
        value,
        PROVIDER_ID_REQUIRED,
        GAME_ID_DECIMAL_MESSAGE,
        GAME_ID_SAFE_MESSAGE,
    )
}

#[derive(Deserialize)]
struct SearchBody {
    #[serde(default)]
    results: Vec<GameBody>,
    count: Option<u32>,
}

#[derive(Deserialize)]
struct GameBody {
    id: i64,
    name: String,
    background_image: Option<String>,
    released: Option<String>,
    rating: Option<f64>,
}

impl From<GameBody> for RawgGame {
    fn from(game: GameBody) -> Self {
        let release_date = blank(game.released);
        Self {
            id: game.id.to_string(),
            title: game.name,
            poster: blank(game.background_image),
            year: year_of(release_date.as_deref()),
            release_date,
            rating: scale_rating(game.rating),
            overview: None,
        }
    }
}
