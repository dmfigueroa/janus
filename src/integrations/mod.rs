//! External provider adapters. Feature operations depend on these traits and
//! never open HTTP themselves.

pub mod comicvine;
pub mod google_books;
pub mod provider;
pub mod rawg;
pub mod tmdb;

use std::sync::Arc;

pub use comicvine::ComicvineCatalog;
pub use google_books::GoogleBooksCatalog;
pub use rawg::RawgCatalog;
pub use tmdb::TmdbCatalog;

/// Every provider client an operation may call.
#[derive(Clone)]
pub struct Providers {
    pub tmdb: Arc<dyn TmdbCatalog>,
    pub rawg: Arc<dyn RawgCatalog>,
    pub google_books: Arc<dyn GoogleBooksCatalog>,
    pub comicvine: Arc<dyn ComicvineCatalog>,
}

impl Providers {
    /// Live clients. Keys are read from the environment on each call.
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
        Self {
            tmdb,
            rawg,
            google_books,
            comicvine,
        }
    }

    /// A caller-supplied TMDB catalog. Other providers stay unconfigured and
    /// their live transports never send a request.
    pub fn tmdb_only(tmdb: Arc<dyn TmdbCatalog>) -> Self {
        Self {
            tmdb,
            rawg: Arc::new(rawg::RawgClient::with_key(
                provider::LiveTransport::query("key"),
                None,
            )),
            google_books: Arc::new(google_books::GoogleBooksClient::with_key(
                provider::LiveTransport::query("key"),
                None,
            )),
            comicvine: Arc::new(comicvine::ComicvineClient::with_key(
                provider::LiveTransport::query("api_key"),
                None,
            )),
        }
    }
}
