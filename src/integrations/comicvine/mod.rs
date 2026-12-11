//! ComicVine volume search, volume details, issue pages, and issue details.
//!
//! The live client reads `COMICVINE_API_KEY` on each call, matching v1. Tests
//! inject [`FixtureTransport`] so provider HTTP never leaves the process.

mod dto;

use crate::integrations::provider::{ApiKey, BoxFuture, JsonTransport, encode_component};

pub use crate::integrations::provider::ProviderFailure as ComicvineFailure;
pub use crate::integrations::provider::{
    FixtureBody, FixtureCall, FixtureRoute, FixtureTransport, LiveTransport,
};

/// Shown when a caller omits the provider ID.
pub const PROVIDER_ID_REQUIRED: &str = "Provider ID is required.";
/// ComicVine IDs are positive decimal integers within JavaScript's safe range.
pub const ID_DECIMAL_MESSAGE: &str = "Provider ID must be a positive decimal integer.";

const PAGE_SIZE: u32 = 20;
const ISSUE_PAGE_LIMIT: u32 = 100;
const ISSUE_CONCURRENCY: usize = 3;
const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

/// One search hit after the poster, year, and overview are derived.
#[derive(Clone, Debug, PartialEq)]
pub struct ComicvineSearchHit {
    pub id: String,
    pub title: String,
    pub poster: Option<String>,
    pub year: Option<String>,
    pub overview: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ComicvineSearchPage {
    pub hits: Vec<ComicvineSearchHit>,
    pub total_results: u32,
}

/// Canonical volume title used as the parent label for expanded issues.
#[derive(Clone, Debug, PartialEq)]
pub struct ComicvineVolume {
    pub title: String,
}

/// Canonical issue fields persisted onto a watchlist item.
#[derive(Clone, Debug, PartialEq)]
pub struct ComicIssue {
    pub id: String,
    pub title: String,
    pub poster: Option<String>,
    pub cover_date: Option<String>,
    pub issue_number: Option<String>,
    pub description: Option<String>,
}

/// One issue plus the volume it belongs to.
#[derive(Clone, Debug, PartialEq)]
pub struct ComicvineIssueDetail {
    pub issue: ComicIssue,
    pub parent_id: String,
    pub parent_title: Option<String>,
}

/// The operations search and addition call. HTTP stays behind this trait.
pub trait ComicvineCatalog: Send + Sync {
    fn search<'a>(
        &'a self,
        query: &'a str,
        page: u32,
    ) -> BoxFuture<'a, Result<ComicvineSearchPage, ComicvineFailure>>;

    fn volume<'a>(
        &'a self,
        volume_id: &'a str,
    ) -> BoxFuture<'a, Result<ComicvineVolume, ComicvineFailure>>;

    fn issues<'a>(
        &'a self,
        volume_id: &'a str,
    ) -> BoxFuture<'a, Result<Vec<ComicIssue>, ComicvineFailure>>;

    fn issue<'a>(
        &'a self,
        issue_id: &'a str,
    ) -> BoxFuture<'a, Result<ComicvineIssueDetail, ComicvineFailure>>;
}

/// ComicVine client over an injected transport.
#[derive(Clone)]
pub struct ComicvineClient<T> {
    transport: T,
    api_key: ApiKey,
}

impl ComicvineClient<LiveTransport> {
    /// Live client. The API key is read from the environment on every call.
    pub fn from_env() -> Self {
        Self {
            transport: LiveTransport::query("api_key").user_agent("JanusApp/1.0"),
            api_key: ApiKey::Environment("COMICVINE_API_KEY"),
        }
    }
}

impl<T> ComicvineClient<T> {
    /// Client that uses a fixed key. `None` or `""` is not configured.
    pub fn with_key(transport: T, api_key: Option<String>) -> Self {
        Self {
            transport,
            api_key: ApiKey::Fixed(api_key),
        }
    }
}

impl<T: JsonTransport> ComicvineCatalog for ComicvineClient<T> {
    fn search<'a>(
        &'a self,
        query: &'a str,
        page: u32,
    ) -> BoxFuture<'a, Result<ComicvineSearchPage, ComicvineFailure>> {
        Box::pin(async move {
            let body = self.get(&search_url(query, page)).await?;
            dto::parse_search(body).map_err(|_| ComicvineFailure::Unavailable)
        })
    }

    fn volume<'a>(
        &'a self,
        volume_id: &'a str,
    ) -> BoxFuture<'a, Result<ComicvineVolume, ComicvineFailure>> {
        Box::pin(async move {
            let volume_id = validate_id(volume_id).map_err(|_| ComicvineFailure::Unavailable)?;
            let body = self.get(&volume_url(volume_id)).await?;
            dto::parse_volume(body).map_err(|_| ComicvineFailure::Unavailable)
        })
    }

    fn issues<'a>(
        &'a self,
        volume_id: &'a str,
    ) -> BoxFuture<'a, Result<Vec<ComicIssue>, ComicvineFailure>> {
        Box::pin(async move {
            let volume_id = validate_id(volume_id).map_err(|_| ComicvineFailure::Unavailable)?;
            let (first_page, total_results) = self.issue_page(volume_id, 0).await?;
            let mut issues = first_page;
            if issues.is_empty() || issues.len() as u32 >= total_results {
                return Ok(issues);
            }
            let offsets: Vec<u32> = (issues.len() as u32..total_results)
                .step_by(ISSUE_PAGE_LIMIT as usize)
                .collect();
            for batch in offsets.chunks(ISSUE_CONCURRENCY) {
                let pages = futures::future::try_join_all(
                    batch
                        .iter()
                        .map(|offset| self.issue_page(volume_id, *offset)),
                )
                .await?;
                for (page, _) in pages {
                    issues.extend(page);
                }
            }
            Ok(issues)
        })
    }

    fn issue<'a>(
        &'a self,
        issue_id: &'a str,
    ) -> BoxFuture<'a, Result<ComicvineIssueDetail, ComicvineFailure>> {
        Box::pin(async move {
            let issue_id = validate_id(issue_id).map_err(|_| ComicvineFailure::Unavailable)?;
            let body = self.get(&issue_url(issue_id)).await?;
            dto::parse_issue_detail(body).map_err(|_| ComicvineFailure::Unavailable)
        })
    }
}

impl<T: JsonTransport> ComicvineClient<T> {
    async fn get(&self, url: &str) -> Result<serde_json::Value, ComicvineFailure> {
        let api_key = self.api_key.current()?;
        self.transport.get_json(url, &api_key).await
    }

    async fn issue_page(
        &self,
        volume_id: &str,
        offset: u32,
    ) -> Result<(Vec<ComicIssue>, u32), ComicvineFailure> {
        let body = self.get(&issues_url(volume_id, offset)).await?;
        dto::parse_issues(body).map_err(|_| ComicvineFailure::Unavailable)
    }
}

fn search_url(query: &str, page: u32) -> String {
    format!(
        "https://comicvine.gamespot.com/api/search/?format=json&resources=volume&query={}&page={page}&limit={PAGE_SIZE}",
        encode_component(query),
    )
}

fn volume_url(volume_id: &str) -> String {
    format!("https://comicvine.gamespot.com/api/volume/4050-{volume_id}/?format=json")
}

fn issues_url(volume_id: &str, offset: u32) -> String {
    format!(
        "https://comicvine.gamespot.com/api/issues/?format=json&filter=volume:{volume_id}&sort=issue_number:asc&field_list=id,name,issue_number,image,cover_date,description,deck&limit={ISSUE_PAGE_LIMIT}&offset={offset}"
    )
}

fn issue_url(issue_id: &str) -> String {
    format!("https://comicvine.gamespot.com/api/issue/4000-{issue_id}/?format=json")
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
    if !is_positive_decimal(value) {
        return Err(ID_DECIMAL_MESSAGE);
    }
    match value.parse::<u64>() {
        Ok(number) if number <= MAX_SAFE_INTEGER => Ok(value),
        _ => Err(ID_DECIMAL_MESSAGE),
    }
}

fn is_positive_decimal(value: &str) -> bool {
    let mut bytes = value.bytes();
    matches!(bytes.next(), Some(b'1'..=b'9')) && bytes.all(|byte| byte.is_ascii_digit())
}
