//! External provider adapters. Feature operations depend on these traits.

pub mod comicvine;
pub mod provider;
pub mod tmdb;

pub use comicvine::ComicvineCatalog;
pub use google_books::GoogleBooksCatalog;
pub use rawg::RawgCatalog;
use std::sync::Arc;
pub use tmdb::TmdbCatalog;

#[derive(Clone)]
pub struct Providers {
    pub tmdb: Arc<dyn TmdbCatalog>,
    pub rawg: Arc<dyn RawgCatalog>,
    pub google_books: Arc<dyn GoogleBooksCatalog>,
    pub comicvine: Arc<dyn ComicvineCatalog>,
}

impl Providers {
    pub fn from_env() -> Self {
        Self {
            tmdb: Arc::new(tmdb::TmdbClient::from_env()),
            rawg: Arc::new(rawg::RawgClient::from_env()),
            google_books: Arc::new(google_books::GoogleBooksClient::from_env()),
            comicvine: Arc::new(comicvine::ComicvineClient::from_env()),
        }
    }

    pub fn new(
        tmdb: Arc<dyn TmdbCatalog>,

        rawg: Arc<dyn RawgCatalog>,

        google_books: Arc<dyn GoogleBooksCatalog>,

        comicvine: Arc<dyn ComicvineCatalog>,
    ) -> Self {
        Self { tmdb, rawg, google_books, comicvine }
    }

    pub fn tmdb_only(tmdb: Arc<dyn TmdbCatalog>) -> Self {
        Self {
            tmdb,
            rawg: Arc::new(rawg::RawgClient::with_key(provider::LiveTransport::query("key"), None)),
            google_books: Arc::new(google_books::GoogleBooksClient::with_key(
                provider::LiveTransport::query("key"),
                None,
            )),
            comicvine: Arc::new(comicvine::ComicvineClient::with_key(provider::LiveTransport::query("api_key"), None)),
        }
    }
}

pub mod rawg {
    use crate::integrations::provider::{
        ApiKey, BoxFuture, JsonTransport, blank, define_provider_client, encode_component, scale_rating,
        validate_positive_decimal, year_of,
    };
    use serde::Deserialize;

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
        fn search<'a>(&'a self, query: &'a str, page: u32) -> BoxFuture<'a, Result<RawgSearchPage, RawgFailure>>;

        fn game<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<RawgGame, RawgFailure>>;
    }

    define_provider_client!(RawgClient, RawgFailure, LiveTransport::query("key"), ApiKey::Environment("RAWG_API_KEY"));

    impl<T: JsonTransport> RawgCatalog for RawgClient<T> {
        fn search<'a>(&'a self, query: &'a str, page: u32) -> BoxFuture<'a, Result<RawgSearchPage, RawgFailure>> {
            Box::pin(async move {
                let url = format!(
                    "https://api.rawg.io/api/games?search={}&page={page}&page_size=20",
                    encode_component(query)
                );
                let body: SearchBody = self.get_typed(&url).await?;
                Ok(RawgSearchPage {
                    hits: body.results.into_iter().map(Into::into).collect(),
                    total_results: body.count.unwrap_or(0),
                })
            })
        }

        fn game<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<RawgGame, RawgFailure>> {
            Box::pin(async move {
                let id = validate_id(id).map_err(|_| RawgFailure::Unavailable)?;
                Ok(self.get_typed::<GameBody>(&format!("https://api.rawg.io/api/games/{id}")).await?.into())
            })
        }
    }

    pub fn validate_id(value: &str) -> Result<&str, &'static str> {
        validate_positive_decimal(value, PROVIDER_ID_REQUIRED, GAME_ID_DECIMAL_MESSAGE, GAME_ID_SAFE_MESSAGE)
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
}

pub mod google_books {
    use crate::integrations::provider::{
        ApiKey, BoxFuture, JsonTransport, blank, define_provider_client, encode_component, scale_rating, year_of,
    };
    use serde::Deserialize;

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
        GoogleBooksFailure,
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
                let body: SearchBody = self.get_typed(&url).await?;
                Ok(GoogleBooksSearchPage {
                    hits: body.items.into_iter().map(Into::into).collect(),
                    total_results: body.total_items.unwrap_or(0),
                })
            })
        }

        fn book<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<Book, GoogleBooksFailure>> {
            Box::pin(async move {
                let id = validate_id(id).map_err(|_| GoogleBooksFailure::Unavailable)?;
                Ok(self
                    .get_typed::<ItemBody>(&format!("https://www.googleapis.com/books/v1/volumes/{id}"))
                    .await?
                    .into())
            })
        }
    }

    pub fn validate_id(value: &str) -> Result<&str, &'static str> {
        let value = value.trim();
        if value.is_empty() {
            return Err(PROVIDER_ID_REQUIRED);
        }
        if value.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-') {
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
                    url.replacen("http:", "https:", 1).replacen("&zoom=1", "&zoom=0", 1).replacen("&edge=curl", "", 1)
                }),
                year: year_of(release_date.as_deref()),
                release_date,
                rating: scale_rating(info.average_rating),
                overview: blank(info.description),
                authors: info.authors,
            }
        }
    }
}
