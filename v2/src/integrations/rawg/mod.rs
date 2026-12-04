//! RAWG game search and details.
//!
//! The live client reads `RAWG_API_KEY` on each call, matching v1. Tests inject
//! [`FixtureTransport`] so provider HTTP never leaves the process.

mod dto;

use crate::integrations::provider::{ApiKey, BoxFuture, JsonTransport, encode_component};

pub use crate::integrations::provider::ProviderFailure as RawgFailure;
pub use crate::integrations::provider::{
    FixtureBody, FixtureCall, FixtureRoute, FixtureTransport, LiveTransport,
};

/// Shown when a caller omits the provider ID.
pub const PROVIDER_ID_REQUIRED: &str = "Provider ID is required.";
/// RAWG IDs are positive decimal integers.
pub const GAME_ID_DECIMAL_MESSAGE: &str = "Provider ID must be a positive decimal integer.";
/// Above this, JavaScript cannot round-trip the ID.
pub const GAME_ID_SAFE_MESSAGE: &str = "Provider ID must be a safe integer.";

const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

/// One search hit after the year, poster, and rating are derived.
#[derive(Clone, Debug, PartialEq)]
pub struct RawgSearchHit {
    pub id: String,
    pub title: String,
    pub poster: Option<String>,
    pub year: Option<String>,
    pub release_date: Option<String>,
    pub rating: Option<f64>,
    pub overview: Option<String>,
}

/// A RAWG search page.
#[derive(Clone, Debug, PartialEq)]
pub struct RawgSearchPage {
    pub hits: Vec<RawgSearchHit>,
    pub total_results: u32,
}

/// Canonical game fields persisted onto a watchlist item.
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

/// The operations search and addition call. HTTP stays behind this trait.
pub trait RawgCatalog: Send + Sync {
    fn search<'a>(
        &'a self,
        query: &'a str,
        page: u32,
    ) -> BoxFuture<'a, Result<RawgSearchPage, RawgFailure>>;

    fn game<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<RawgGame, RawgFailure>>;
}

/// RAWG client over an injected transport.
#[derive(Clone)]
pub struct RawgClient<T> {
    transport: T,
    api_key: ApiKey,
}

impl RawgClient<LiveTransport> {
    /// Live client. The API key is read from the environment on every call.
    pub fn from_env() -> Self {
        Self {
            transport: LiveTransport::query("key"),
            api_key: ApiKey::Environment("RAWG_API_KEY"),
        }
    }
}

impl<T> RawgClient<T> {
    /// Client that uses a fixed key. `None` or `""` is not configured.
    pub fn with_key(transport: T, api_key: Option<String>) -> Self {
        Self {
            transport,
            api_key: ApiKey::Fixed(api_key),
        }
    }
}

impl<T: JsonTransport> RawgCatalog for RawgClient<T> {
    fn search<'a>(
        &'a self,
        query: &'a str,
        page: u32,
    ) -> BoxFuture<'a, Result<RawgSearchPage, RawgFailure>> {
        Box::pin(async move {
            let url = format!(
                "https://api.rawg.io/api/games?search={}&page={page}&page_size=20",
                encode_component(query),
            );
            let body = self.get(&url).await?;
            dto::parse_search(body).map_err(|_| RawgFailure::Unavailable)
        })
    }

    fn game<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<RawgGame, RawgFailure>> {
        Box::pin(async move {
            let id = validate_id(id).map_err(|_| RawgFailure::Unavailable)?;
            let body = self
                .get(&format!("https://api.rawg.io/api/games/{id}"))
                .await?;
            dto::parse_game(body).map_err(|_| RawgFailure::Unavailable)
        })
    }
}

impl<T: JsonTransport> RawgClient<T> {
    async fn get(&self, url: &str) -> Result<serde_json::Value, RawgFailure> {
        let api_key = self.api_key.current()?;
        self.transport.get_json(url, &api_key).await
    }
}

/// Validates an ID at a web or MCP boundary before any provider call.
///
/// # Errors
///
/// Returns the caller-facing message for an empty, non-decimal, or unsafe value.
pub fn validate_id(value: &str) -> Result<&str, &'static str> {
    let value = value.trim();
    if value.is_empty() {
        return Err(PROVIDER_ID_REQUIRED);
    }
    if !is_positive_decimal(value) {
        return Err(GAME_ID_DECIMAL_MESSAGE);
    }
    match value.parse::<u64>() {
        Ok(number) if number <= MAX_SAFE_INTEGER => Ok(value),
        _ => Err(GAME_ID_SAFE_MESSAGE),
    }
}

fn is_positive_decimal(value: &str) -> bool {
    let mut bytes = value.bytes();
    matches!(bytes.next(), Some(b'1'..=b'9')) && bytes.all(|byte| byte.is_ascii_digit())
}
