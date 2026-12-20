use crate::integrations::provider::{
    ApiKey, BoxFuture, JsonTransport, blank, define_provider_client, encode_component,
    scale_rating, year_of,
};
use serde::Deserialize;

pub use crate::integrations::provider::ProviderFailure as GoogleBooksFailure;
pub use crate::integrations::provider::{
    FixtureBody, FixtureCall, FixtureRoute, FixtureTransport, LiveTransport,
};

pub const PROVIDER_ID_REQUIRED: &str = "Provider ID is required.";
pub const BOOK_ID_MESSAGE: &str = "Provider ID must be a Google Books volume id.";
const PAGE_SIZE: u32 = 20;

#[derive(Clone, Debug, PartialEq)]
pub struct GoogleBooksSearchPage {
    pub hits: Vec<Book>,
    pub total_results: u32,
}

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

pub trait GoogleBooksCatalog: Send + Sync {
    fn search<'a>(
        &'a self,
        query: &'a str,
        page: u32,
    ) -> BoxFuture<'a, Result<GoogleBooksSearchPage, GoogleBooksFailure>>;
    fn book<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<Book, GoogleBooksFailure>>;
}

define_provider_client!(
    GoogleBooksClient,
    LiveTransport::query("key"),
    ApiKey::Environment("GOOGLE_BOOKS_API_KEY")
);

impl<T: JsonTransport> GoogleBooksCatalog for GoogleBooksClient<T> {
    fn search<'a>(
        &'a self,
        query: &'a str,
        page: u32,
    ) -> BoxFuture<'a, Result<GoogleBooksSearchPage, GoogleBooksFailure>> {
        Box::pin(async move {
            let start = page.saturating_sub(1).saturating_mul(PAGE_SIZE);
            let url = format!(
                "https://www.googleapis.com/books/v1/volumes?q={}&startIndex={start}&maxResults={PAGE_SIZE}",
                encode_component(query)
            );
            let body: SearchBody = serde_json::from_value(self.get(&url).await?)
                .map_err(|_| GoogleBooksFailure::Unavailable)?;
            Ok(GoogleBooksSearchPage {
                hits: body.items.into_iter().map(Into::into).collect(),
                total_results: body.total_items.unwrap_or(0),
            })
        })
    }

    fn book<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<Book, GoogleBooksFailure>> {
        Box::pin(async move {
            let id = validate_id(id).map_err(|_| GoogleBooksFailure::Unavailable)?;
            let item: ItemBody = serde_json::from_value(
                self.get(&format!("https://www.googleapis.com/books/v1/volumes/{id}"))
                    .await?,
            )
            .map_err(|_| GoogleBooksFailure::Unavailable)?;
            Ok(item.into())
        })
    }
}

pub fn validate_id(value: &str) -> Result<&str, &'static str> {
    let value = value.trim();
    if value.is_empty() {
        return Err(PROVIDER_ID_REQUIRED);
    }
    if value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        Ok(value)
    } else {
        Err(BOOK_ID_MESSAGE)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchBody {
    #[serde(default)]
    items: Vec<ItemBody>,
    total_items: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItemBody {
    id: String,
    volume_info: VolumeInfoBody,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VolumeInfoBody {
    title: Option<String>,
    authors: Option<Vec<String>>,
    image_links: Option<ImageLinksBody>,
    published_date: Option<String>,
    average_rating: Option<f64>,
    description: Option<String>,
}

#[derive(Deserialize)]
struct ImageLinksBody {
    thumbnail: Option<String>,
}

impl From<ItemBody> for Book {
    fn from(item: ItemBody) -> Self {
        let info = item.volume_info;
        let release_date = blank(info.published_date);
        Self {
            id: item.id,
            title: blank(info.title).unwrap_or_else(|| "Unknown Title".into()),
            poster: blank(info.image_links.and_then(|links| links.thumbnail)).map(|url| {
                url.replacen("http:", "https:", 1)
                    .replacen("&zoom=1", "&zoom=0", 1)
                    .replacen("&edge=curl", "", 1)
            }),
            year: year_of(release_date.as_deref()),
            release_date,
            rating: scale_rating(info.average_rating),
            overview: blank(info.description),
            authors: info.authors,
        }
    }
}
