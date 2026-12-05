//! Addition requests after the HTTP and MCP edges have parsed them.
//!
//! Invalid combinations never reach this enum. Provider clients are passed to
//! the operation so tests can cover both codes without changing the environment.

use super::destination::InsertionPosition;

/// Where the new rows go, once the caller has paired anchors with a reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InsertionIntent {
    pub position: Option<InsertionPosition>,
    pub reference_item_id: Option<i64>,
}

/// One provider addition the write path can execute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaAddition {
    Movie {
        watchlist_id: i64,
        tmdb_id: u64,
        insertion: InsertionIntent,
    },
    Television {
        watchlist_id: i64,
        show_id: u64,
        title: String,
        insertion: InsertionIntent,
    },
    Episode {
        watchlist_id: i64,
        episode_id: u64,
        show_id: u64,
        show_title: Option<String>,
        insertion: InsertionIntent,
    },
    Game {
        watchlist_id: i64,
        rawg_id: String,
        insertion: InsertionIntent,
    },
    Book {
        watchlist_id: i64,
        google_books_id: String,
        insertion: InsertionIntent,
    },
    ComicVolume {
        watchlist_id: i64,
        volume_id: String,
        title: String,
        insertion: InsertionIntent,
    },
    ComicIssue {
        watchlist_id: i64,
        issue_id: String,
        parent: Option<ComicParent>,
        insertion: InsertionIntent,
    },
    Deprecated {
        watchlist_id: i64,
        insertion: InsertionIntent,
    },
}

/// Optional parent context supplied with a single issue addition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComicParent {
    pub provider_id: Option<String>,
    pub title: Option<String>,
}

impl MediaAddition {
    pub(crate) fn movie(watchlist_id: i64, tmdb_id: u64, insertion: InsertionIntent) -> Self {
        Self::Movie {
            watchlist_id,
            tmdb_id,
            insertion,
        }
    }

    pub(crate) fn television(
        watchlist_id: i64,
        show_id: u64,
        title: String,
        insertion: InsertionIntent,
    ) -> Self {
        Self::Television {
            watchlist_id,
            show_id,
            title,
            insertion,
        }
    }

    pub(crate) fn episode(
        watchlist_id: i64,
        episode_id: u64,
        show_id: u64,
        show_title: Option<String>,
        insertion: InsertionIntent,
    ) -> Self {
        Self::Episode {
            watchlist_id,
            episode_id,
            show_id,
            show_title,
            insertion,
        }
    }

    pub(crate) fn game(watchlist_id: i64, rawg_id: String, insertion: InsertionIntent) -> Self {
        Self::Game {
            watchlist_id,
            rawg_id,
            insertion,
        }
    }

    pub(crate) fn book(
        watchlist_id: i64,
        google_books_id: String,
        insertion: InsertionIntent,
    ) -> Self {
        Self::Book {
            watchlist_id,
            google_books_id,
            insertion,
        }
    }

    pub(crate) fn comic_volume(
        watchlist_id: i64,
        volume_id: String,
        title: String,
        insertion: InsertionIntent,
    ) -> Self {
        Self::ComicVolume {
            watchlist_id,
            volume_id,
            title,
            insertion,
        }
    }

    pub(crate) fn comic_issue(
        watchlist_id: i64,
        issue_id: String,
        parent: Option<ComicParent>,
        insertion: InsertionIntent,
    ) -> Self {
        Self::ComicIssue {
            watchlist_id,
            issue_id,
            parent,
            insertion,
        }
    }

    pub(crate) fn deprecated(watchlist_id: i64, insertion: InsertionIntent) -> Self {
        Self::Deprecated {
            watchlist_id,
            insertion,
        }
    }

    pub(super) fn watchlist_id(&self) -> i64 {
        match self {
            Self::Movie { watchlist_id, .. }
            | Self::Television { watchlist_id, .. }
            | Self::Episode { watchlist_id, .. }
            | Self::Game { watchlist_id, .. }
            | Self::Book { watchlist_id, .. }
            | Self::ComicVolume { watchlist_id, .. }
            | Self::ComicIssue { watchlist_id, .. }
            | Self::Deprecated { watchlist_id, .. } => *watchlist_id,
        }
    }

    pub(super) fn insertion(&self) -> &InsertionIntent {
        match self {
            Self::Movie { insertion, .. }
            | Self::Television { insertion, .. }
            | Self::Episode { insertion, .. }
            | Self::Game { insertion, .. }
            | Self::Book { insertion, .. }
            | Self::ComicVolume { insertion, .. }
            | Self::ComicIssue { insertion, .. }
            | Self::Deprecated { insertion, .. } => insertion,
        }
    }
}
