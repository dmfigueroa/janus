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
