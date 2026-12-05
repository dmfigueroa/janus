//! External provider adapters. Feature operations depend on these traits and
//! never open HTTP themselves.

pub mod google_books;
pub mod provider;
pub mod rawg;
pub mod tmdb;

use std::sync::Arc;

pub use google_books::GoogleBooksCatalog;
pub use rawg::RawgCatalog;
pub use tmdb::TmdbCatalog;

/// Every provider client an operation may call, plus the configured flags that
/// only select a failure code.
#[derive(Clone)]
pub struct Providers {
    pub tmdb: Arc<dyn TmdbCatalog>,
    pub rawg: Arc<dyn RawgCatalog>,
    pub google_books: Arc<dyn GoogleBooksCatalog>,
    pub comicvine_configured: bool,
}

impl Providers {
    /// Live clients. Keys are read from the environment on each call.
    pub fn from_env() -> Self {
        Self {
            tmdb: Arc::new(tmdb::TmdbClient::from_env()),
            rawg: Arc::new(rawg::RawgClient::from_env()),
            google_books: Arc::new(google_books::GoogleBooksClient::from_env()),
            comicvine_configured: provider::env_present("COMICVINE_API_KEY"),
        }
    }

    pub fn new(
        tmdb: Arc<dyn TmdbCatalog>,
        rawg: Arc<dyn RawgCatalog>,
        google_books: Arc<dyn GoogleBooksCatalog>,
        comicvine_configured: bool,
    ) -> Self {
        Self {
            tmdb,
            rawg,
            google_books,
            comicvine_configured,
        }
    }

    /// A caller-supplied TMDB catalog. RAWG and Google Books stay unconfigured
    /// and their live transports never send a request.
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
            comicvine_configured: false,
        }
    }
}
