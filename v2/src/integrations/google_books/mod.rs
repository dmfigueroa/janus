//! Google Books volume search and details.
//!
//! The live client reads `GOOGLE_BOOKS_API_KEY` on each call, matching v1.
//! Tests inject [`FixtureTransport`] so provider HTTP never leaves the process.

mod dto;

use crate::integrations::provider::{ApiKey, BoxFuture, JsonTransport, encode_component};

pub use crate::integrations::provider::ProviderFailure as GoogleBooksFailure;
pub use crate::integrations::provider::{
    FixtureBody, FixtureCall, FixtureRoute, FixtureTransport, LiveTransport,
};

/// Shown when a caller omits the provider ID.
pub const PROVIDER_ID_REQUIRED: &str = "Provider ID is required.";
/// Google Books volume IDs are letters, digits, underscores, and hyphens.
pub const BOOK_ID_MESSAGE: &str = "Provider ID must be a Google Books volume id.";

const PAGE_SIZE: u32 = 20;

/// One search hit after the poster, year, and rating are derived.
#[derive(Clone, Debug, PartialEq)]
pub struct GoogleBooksSearchHit {
    pub id: String,
    pub title: String,
    pub poster: Option<String>,
    pub year: Option<String>,
    pub release_date: Option<String>,
    pub rating: Option<f64>,
    pub overview: Option<String>,
    pub authors: Option<Vec<String>>,
}

/// A Google Books search page.
#[derive(Clone, Debug, PartialEq)]
pub struct GoogleBooksSearchPage {
    pub hits: Vec<GoogleBooksSearchHit>,
    pub total_results: u32,
}

/// Canonical book fields persisted onto a watchlist item.
#[derive(Clone, Debug, PartialEq)]
pub struct Book {
    pub id: String,
    pub title: String,
    pub poster: Option<String>,
    pub year: Option<String>,
    pub release_date: Option<String>,
    pub rating: Option<f64>,
    pub overview: Option<String>,
    pub authors: Option<Vec<String>>,
}

/// The operations search and addition call. HTTP stays behind this trait.
pub trait GoogleBooksCatalog: Send + Sync {
    fn search<'a>(
        &'a self,
        query: &'a str,
        page: u32,
    ) -> BoxFuture<'a, Result<GoogleBooksSearchPage, GoogleBooksFailure>>;

    fn book<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<Book, GoogleBooksFailure>>;
}

/// Google Books client over an injected transport.
#[derive(Clone)]
pub struct GoogleBooksClient<T> {
    transport: T,
    api_key: ApiKey,
}

impl GoogleBooksClient<LiveTransport> {
    /// Live client. The API key is read from the environment on every call.
    pub fn from_env() -> Self {
        Self {
            transport: LiveTransport::query("key"),
            api_key: ApiKey::Environment("GOOGLE_BOOKS_API_KEY"),
        }
    }
}

impl<T> GoogleBooksClient<T> {
    /// Client that uses a fixed key. `None` or `""` is not configured.
    pub fn with_key(transport: T, api_key: Option<String>) -> Self {
        Self {
            transport,
            api_key: ApiKey::Fixed(api_key),
        }
    }
}

impl<T: JsonTransport> GoogleBooksCatalog for GoogleBooksClient<T> {
    fn search<'a>(
        &'a self,
        query: &'a str,
        page: u32,
    ) -> BoxFuture<'a, Result<GoogleBooksSearchPage, GoogleBooksFailure>> {
        Box::pin(async move {
            let start_index = page.saturating_sub(1).saturating_mul(PAGE_SIZE);
            let url = format!(
                "https://www.googleapis.com/books/v1/volumes?q={}&startIndex={start_index}&maxResults={PAGE_SIZE}",
                encode_component(query),
            );
            let body = self.get(&url).await?;
            dto::parse_search(body).map_err(|_| GoogleBooksFailure::Unavailable)
        })
    }

    fn book<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<Book, GoogleBooksFailure>> {
        Box::pin(async move {
            let id = validate_id(id).map_err(|_| GoogleBooksFailure::Unavailable)?;
            let body = self
                .get(&format!("https://www.googleapis.com/books/v1/volumes/{id}"))
                .await?;
            dto::parse_book(body).map_err(|_| GoogleBooksFailure::Unavailable)
        })
    }
}

impl<T: JsonTransport> GoogleBooksClient<T> {
    async fn get(&self, url: &str) -> Result<serde_json::Value, GoogleBooksFailure> {
        let api_key = self.api_key.current()?;
        self.transport.get_json(url, &api_key).await
    }
}

/// Validates an ID at a web or MCP boundary before any provider call.
///
/// # Errors
///
/// Returns the caller-facing message for an empty or malformed value.
pub fn validate_id(value: &str) -> Result<&str, &'static str> {
    let value = value.trim();
    if value.is_empty() {
        return Err(PROVIDER_ID_REQUIRED);
    }
    if is_volume_id(value) {
        Ok(value)
    } else {
        Err(BOOK_ID_MESSAGE)
    }
}

fn is_volume_id(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}
