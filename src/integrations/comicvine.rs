use crate::integrations::provider::{
    ApiKey, BoxFuture, JsonTransport, blank, define_provider_client, encode_component, first_text,
    validate_positive_decimal,
};
use futures::stream::{self, StreamExt, TryStreamExt};
use serde::{Deserialize, de::DeserializeOwned};

pub use crate::integrations::provider::ProviderFailure as ComicvineFailure;
pub use crate::integrations::provider::{
    FixtureBody, FixtureCall, FixtureRoute, FixtureTransport, LiveTransport,
};

pub const PROVIDER_ID_REQUIRED: &str = "Provider ID is required.";
pub const ID_DECIMAL_MESSAGE: &str = "Provider ID must be a positive decimal integer.";
const PAGE_SIZE: u32 = 20;
const ISSUE_PAGE_LIMIT: u32 = 100;
const ISSUE_CONCURRENCY: usize = 3;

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

#[derive(Clone, Debug, PartialEq)]
pub struct ComicvineVolume {
    pub title: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ComicIssue {
    pub id: String,
    pub title: String,
    pub poster: Option<String>,
    pub cover_date: Option<String>,
    pub issue_number: Option<String>,
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ComicvineIssueDetail {
    pub issue: ComicIssue,
    pub parent_id: String,
    pub parent_title: Option<String>,
}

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

define_provider_client!(
    ComicvineClient,
    LiveTransport::query("api_key").user_agent("JanusApp/1.0"),
    ApiKey::Environment("COMICVINE_API_KEY")
);

impl<T: JsonTransport> ComicvineClient<T> {
    async fn fetch<R: DeserializeOwned>(&self, url: &str) -> Result<Envelope<R>, ComicvineFailure> {
        let body: Envelope<R> = serde_json::from_value(self.get(url).await?)
            .map_err(|_| ComicvineFailure::Unavailable)?;
        (body.error == "OK")
            .then_some(body)
            .ok_or(ComicvineFailure::Unavailable)
    }

    async fn issue_page(
        &self,
        volume_id: &str,
        offset: u32,
    ) -> Result<(Vec<ComicIssue>, u32), ComicvineFailure> {
        let url = format!(
            "https://comicvine.gamespot.com/api/issues/?format=json&filter=volume:{volume_id}&sort=issue_number:asc&field_list=id,name,issue_number,image,cover_date&limit={ISSUE_PAGE_LIMIT}&offset={offset}"
        );
        let body: Envelope<Vec<IssueBody>> = self.fetch(&url).await?;
        let total = body
            .number_of_total_results
            .ok_or(ComicvineFailure::Unavailable)?;
        Ok((body.results.into_iter().map(Into::into).collect(), total))
    }
}

impl<T: JsonTransport> ComicvineCatalog for ComicvineClient<T> {
    fn search<'a>(
        &'a self,
        query: &'a str,
        page: u32,
    ) -> BoxFuture<'a, Result<ComicvineSearchPage, ComicvineFailure>> {
        Box::pin(async move {
            let url = format!(
                "https://comicvine.gamespot.com/api/search/?format=json&resources=volume&query={}&page={page}&limit={PAGE_SIZE}",
                encode_component(query)
            );
            let body: Envelope<Vec<VolumeBody>> = self.fetch(&url).await?;
            Ok(ComicvineSearchPage {
                hits: body.results.into_iter().map(Into::into).collect(),
                total_results: body
                    .number_of_total_results
                    .ok_or(ComicvineFailure::Unavailable)?,
            })
        })
    }

    fn volume<'a>(
        &'a self,
        volume_id: &'a str,
    ) -> BoxFuture<'a, Result<ComicvineVolume, ComicvineFailure>> {
        Box::pin(async move {
            let id = validate_id(volume_id).map_err(|_| ComicvineFailure::Unavailable)?;
            let body: Envelope<VolumeResult> = self
                .fetch(&format!(
                    "https://comicvine.gamespot.com/api/volume/4050-{id}/?format=json"
                ))
                .await?;
            Ok(ComicvineVolume {
                title: blank(body.results.name).unwrap_or_else(|| "Unknown Title".into()),
            })
        })
    }

    fn issues<'a>(
        &'a self,
        volume_id: &'a str,
    ) -> BoxFuture<'a, Result<Vec<ComicIssue>, ComicvineFailure>> {
        Box::pin(async move {
            let id = validate_id(volume_id).map_err(|_| ComicvineFailure::Unavailable)?;
            let (mut issues, total) = self.issue_page(id, 0).await?;
            if issues.is_empty() || issues.len() as u32 >= total {
                return Ok(issues);
            }
            let offsets: Vec<u32> = (issues.len() as u32..total)
                .step_by(ISSUE_PAGE_LIMIT as usize)
                .collect();
            let pages: Vec<_> = stream::iter(offsets)
                .map(|offset| self.issue_page(id, offset))
                .buffered(ISSUE_CONCURRENCY)
                .try_collect()
                .await?;
            for (page, _) in pages {
                issues.extend(page);
            }
            Ok(issues)
        })
    }

    fn issue<'a>(
        &'a self,
        issue_id: &'a str,
    ) -> BoxFuture<'a, Result<ComicvineIssueDetail, ComicvineFailure>> {
        Box::pin(async move {
            let id = validate_id(issue_id).map_err(|_| ComicvineFailure::Unavailable)?;
            let body: Envelope<IssueDetailResult> = self
                .fetch(&format!(
                    "https://comicvine.gamespot.com/api/issue/4000-{id}/?format=json"
                ))
                .await?;
            Ok(ComicvineIssueDetail {
                issue: body.results.item.into(),
                parent_id: body.results.volume.id.to_string(),
                parent_title: blank(body.results.volume.name),
            })
        })
    }
}

pub fn validate_id(value: &str) -> Result<&str, &'static str> {
    validate_positive_decimal(
        value,
        PROVIDER_ID_REQUIRED,
        ID_DECIMAL_MESSAGE,
        ID_DECIMAL_MESSAGE,
    )
}

#[derive(Deserialize)]
struct Envelope<R> {
    error: String,
    number_of_total_results: Option<u32>,
    results: R,
}

#[derive(Deserialize)]
struct VolumeResult {
    name: Option<String>,
}

#[derive(Deserialize)]
struct IssueDetailResult {
    #[serde(flatten)]
    item: IssueBody,
    volume: VolumeParent,
}

#[derive(Deserialize)]
struct VolumeParent {
    id: u64,
    name: Option<String>,
}

#[derive(Deserialize)]
struct VolumeBody {
    id: u64,
    name: Option<String>,
    image: Option<ImageBody>,
    start_year: Option<String>,
    deck: Option<String>,
    description: Option<String>,
}

#[derive(Deserialize)]
struct IssueBody {
    id: u64,
    name: Option<String>,
    issue_number: Option<String>,
    image: Option<ImageBody>,
    cover_date: Option<String>,
    description: Option<String>,
    deck: Option<String>,
}

#[derive(Deserialize)]
struct ImageBody {
    medium_url: Option<String>,
    small_url: Option<String>,
}

impl From<VolumeBody> for ComicvineSearchHit {
    fn from(item: VolumeBody) -> Self {
        Self {
            id: item.id.to_string(),
            title: blank(item.name).unwrap_or_else(|| "Unknown Title".into()),
            poster: item
                .image
                .and_then(|image| first_text(image.medium_url, image.small_url)),
            year: blank(item.start_year),
            overview: first_text(item.deck, item.description),
        }
    }
}

impl From<IssueBody> for ComicIssue {
    fn from(item: IssueBody) -> Self {
        let title = blank(item.name).unwrap_or_else(|| {
            format!(
                "Issue #{}",
                item.issue_number.as_deref().unwrap_or("undefined")
            )
        });
        Self {
            id: item.id.to_string(),
            title,
            poster: item
                .image
                .and_then(|image| first_text(image.medium_url, image.small_url)),
            cover_date: blank(item.cover_date),
            issue_number: blank(item.issue_number),
            description: first_text(item.description, item.deck),
        }
    }
}
