use super::super::ItemOrderMode;

pub const INSERTION_CHOICE_MESSAGE: &str = "Choose where to insert this item in the custom order.";
pub const NOT_CUSTOM_MODE_MESSAGE: &str = "Anchored insertion is only available in custom mode.";
pub const WATCHLIST_NOT_FOUND_MESSAGE: &str = "Watchlist not found.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertionPosition {
    Beginning,
    End,
    Before,
    After,
}

impl InsertionPosition {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "beginning" => Self::Beginning,
            "end" => Self::End,
            "before" => Self::Before,
            "after" => Self::After,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Beginning => "beginning",
            Self::End => "end",
            Self::Before => "before",
            Self::After => "after",
        }
    }

    pub fn is_anchor(self) -> bool {
        matches!(self, Self::Before | Self::After)
    }
}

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
        let missing = "Reference item is required for anchored insertion.";
        Ok(match position {
            None => None,
            Some(InsertionPosition::Beginning) => Some(Self::Beginning),
            Some(InsertionPosition::End) => Some(Self::End),
            Some(InsertionPosition::Before) => {
                Some(Self::Before(reference_item_id.ok_or(missing)?))
            }
            Some(InsertionPosition::After) => Some(Self::After(reference_item_id.ok_or(missing)?)),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestinationFailure {
    NotFound,
    InsertionChoiceRequired,
    NotCustomMode,
}

impl DestinationFailure {
    pub fn code(self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::InsertionChoiceRequired => "insertion_choice_required",
            Self::NotCustomMode => "not_custom_mode",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::NotFound => WATCHLIST_NOT_FOUND_MESSAGE,
            Self::InsertionChoiceRequired => INSERTION_CHOICE_MESSAGE,
            Self::NotCustomMode => NOT_CUSTOM_MODE_MESSAGE,
        }
    }
}

/// `order_mode: None` means the watchlist row does not exist.
pub fn validate_addition_destination(
    order_mode: Option<ItemOrderMode>,
    position: Option<InsertionPosition>,
) -> Result<(), DestinationFailure> {
    match order_mode {
        None => Err(DestinationFailure::NotFound),
        Some(ItemOrderMode::Custom) if position.is_none() => {
            Err(DestinationFailure::InsertionChoiceRequired)
        }
        Some(ItemOrderMode::Release) if position.is_some_and(InsertionPosition::is_anchor) => {
            Err(DestinationFailure::NotCustomMode)
        }
        Some(_) => Ok(()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComicParent {
    pub provider_id: Option<String>,
    pub title: Option<String>,
}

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
