//! Addition requests after the HTTP and MCP edges have parsed them.
//!
//! Invalid combinations never reach this enum. Provider clients are passed to
//! the operation so tests can cover both codes without changing the environment.

use super::destination::InsertionPosition;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertionIntent {
    Beginning,
    End,
    Before(i64),
    After(i64),
}

impl InsertionIntent {
    pub fn from_parts(
        position: Option<InsertionPosition>,
        reference_item_id: Option<i64>,
    ) -> Result<Option<Self>, &'static str> {
        Ok(match position {
            None => None,
            Some(InsertionPosition::Beginning) => Some(Self::Beginning),
            Some(InsertionPosition::End) => Some(Self::End),
            Some(InsertionPosition::Before) => Some(Self::Before(
                reference_item_id.ok_or("Reference item is required for anchored insertion.")?,
            )),
            Some(InsertionPosition::After) => Some(Self::After(
                reference_item_id.ok_or("Reference item is required for anchored insertion.")?,
            )),
        })
    }

    pub fn position(self) -> InsertionPosition {
        match self {
            Self::Beginning => InsertionPosition::Beginning,
            Self::End => InsertionPosition::End,
            Self::Before(_) => InsertionPosition::Before,
            Self::After(_) => InsertionPosition::After,
        }
    }

    pub fn reference_item_id(self) -> Option<i64> {
        match self {
            Self::Before(id) | Self::After(id) => Some(id),
            Self::Beginning | Self::End => None,
        }
    }
}

/// One provider addition the write path can execute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaAddition {
    Movie {
        watchlist_id: i64,
        tmdb_id: u64,
        insertion: Option<InsertionIntent>,
    },
    Television {
        watchlist_id: i64,
        show_id: u64,
        title: String,
        insertion: Option<InsertionIntent>,
    },
    Episode {
        watchlist_id: i64,
        episode_id: u64,
        show_id: u64,
        show_title: Option<String>,
        insertion: Option<InsertionIntent>,
    },
    Game {
        watchlist_id: i64,
        rawg_id: String,
        insertion: Option<InsertionIntent>,
    },
    Book {
        watchlist_id: i64,
        google_books_id: String,
        insertion: Option<InsertionIntent>,
    },
    ComicVolume {
        watchlist_id: i64,
        volume_id: String,
        title: String,
        insertion: Option<InsertionIntent>,
    },
    ComicIssue {
        watchlist_id: i64,
        issue_id: String,
        parent: Option<ComicParent>,
        insertion: Option<InsertionIntent>,
    },
    Deprecated {
        watchlist_id: i64,
        insertion: Option<InsertionIntent>,
    },
}

/// Optional parent context supplied with a single issue addition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComicParent {
    pub provider_id: Option<String>,
    pub title: Option<String>,
}

impl MediaAddition {
    pub(crate) fn movie(
        watchlist_id: i64,
        tmdb_id: u64,
        insertion: Option<InsertionIntent>,
    ) -> Self {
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
        insertion: Option<InsertionIntent>,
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
        insertion: Option<InsertionIntent>,
    ) -> Self {
        Self::Episode {
            watchlist_id,
            episode_id,
            show_id,
            show_title,
            insertion,
        }
    }

    pub(crate) fn game(
        watchlist_id: i64,
        rawg_id: String,
        insertion: Option<InsertionIntent>,
    ) -> Self {
        Self::Game {
            watchlist_id,
            rawg_id,
            insertion,
        }
    }

    pub(crate) fn book(
        watchlist_id: i64,
        google_books_id: String,
        insertion: Option<InsertionIntent>,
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
        insertion: Option<InsertionIntent>,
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
        insertion: Option<InsertionIntent>,
    ) -> Self {
        Self::ComicIssue {
            watchlist_id,
            issue_id,
            parent,
            insertion,
        }
    }

    pub(crate) fn deprecated(watchlist_id: i64, insertion: Option<InsertionIntent>) -> Self {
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

    pub(super) fn insertion(&self) -> Option<InsertionIntent> {
        match self {
            Self::Movie { insertion, .. }
            | Self::Television { insertion, .. }
            | Self::Episode { insertion, .. }
            | Self::Game { insertion, .. }
            | Self::Book { insertion, .. }
            | Self::ComicVolume { insertion, .. }
            | Self::ComicIssue { insertion, .. }
            | Self::Deprecated { insertion, .. } => *insertion,
        }
    }
}
