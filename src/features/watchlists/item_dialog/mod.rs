mod parse;
mod spec;

pub use super::item_metadata::WatchlistItemChanges;
pub use spec::MediaEditSpec;

use super::item_metadata::{PosterPath, format_vote_average};
use super::{FieldPatch, MediaType, WatchlistItem};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemInvalidField {
    Title,
    ParentTitle,
    Authors,
    Season,
    Episode,
    ReleaseDate,
    Runtime,
    VoteAverage,
    PosterPath,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemEditEncoding {
    Form,
    Json,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthorsDraft {
    Text(String),
    List(Vec<String>),
}

impl AuthorsDraft {
    pub fn display_value(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::List(values) => values.join(", "),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemEditForm {
    pub watchlist_id: i64,
    pub item_id: i64,
    pub action: String,
    pub spec: MediaEditSpec,
    pub item_title: String,
    pub title: String,
    pub parent_title: String,
    pub authors: String,
    pub season: String,
    pub episode: String,
    pub release_date: String,
    pub runtime: String,
    pub vote_average: String,
    pub poster_path: String,
    pub poster_preview_url: Option<String>,
    pub error: Option<String>,
    pub invalid_field: Option<ItemInvalidField>,
}

impl ItemEditForm {
    pub fn for_item(item: &WatchlistItem) -> Self {
        let poster_path = item.poster_path.clone().unwrap_or_default();
        let poster_preview_url = preview_url_for(&poster_path);
        Self {
            watchlist_id: item.watchlist_id,
            item_id: item.id,
            action: format!("/watchlists/{}/items/{}", item.watchlist_id, item.id),
            spec: MediaEditSpec::for_media_type(item.media_type),
            item_title: item.title.clone(),
            title: item.title.clone(),
            parent_title: item.parent_title.clone().unwrap_or_default(),
            authors: item.authors.as_deref().unwrap_or(&[]).join(", "),
            season: item
                .season
                .map(|value| value.to_string())
                .unwrap_or_default(),
            episode: item.episode.clone().unwrap_or_default(),
            release_date: item.release_date.clone().unwrap_or_default(),
            runtime: item
                .runtime
                .filter(|&value| value > 0)
                .map(|value| value.to_string())
                .unwrap_or_default(),
            vote_average: format_vote_average(item.vote_average),
            poster_path,
            poster_preview_url,
            error: None,
            invalid_field: None,
        }
    }

    pub fn missing(watchlist_id: i64, item_id: i64) -> Self {
        Self {
            watchlist_id,
            item_id,
            action: format!("/watchlists/{watchlist_id}/items/{item_id}"),
            spec: MediaEditSpec::for_media_type(MediaType::Movie),
            item_title: String::new(),
            title: String::new(),
            parent_title: String::new(),
            authors: String::new(),
            season: String::new(),
            episode: String::new(),
            release_date: String::new(),
            runtime: String::new(),
            vote_average: String::new(),
            poster_path: String::new(),
            poster_preview_url: None,
            error: Some(ItemEditFailure::NotFound.message().into()),
            invalid_field: None,
        }
    }

    pub fn title_invalid(&self) -> bool {
        self.invalid_field == Some(ItemInvalidField::Title)
    }

    pub fn parent_title_invalid(&self) -> bool {
        self.invalid_field == Some(ItemInvalidField::ParentTitle)
    }

    pub fn authors_invalid(&self) -> bool {
        self.invalid_field == Some(ItemInvalidField::Authors)
    }

    pub fn season_invalid(&self) -> bool {
        self.invalid_field == Some(ItemInvalidField::Season)
    }

    pub fn episode_invalid(&self) -> bool {
        self.invalid_field == Some(ItemInvalidField::Episode)
    }

    pub fn release_date_invalid(&self) -> bool {
        self.invalid_field == Some(ItemInvalidField::ReleaseDate)
    }

    pub fn runtime_invalid(&self) -> bool {
        self.invalid_field == Some(ItemInvalidField::Runtime)
    }

    pub fn vote_average_invalid(&self) -> bool {
        self.invalid_field == Some(ItemInvalidField::VoteAverage)
    }

    pub fn poster_invalid(&self) -> bool {
        self.invalid_field == Some(ItemInvalidField::PosterPath)
    }

    pub fn show_sequence_row(&self) -> bool {
        self.spec.season && self.spec.episode_label.is_some()
    }

    pub fn show_metrics_row(&self) -> bool {
        self.spec.runtime && self.spec.rating
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemEditInput {
    pub title: FieldPatch<String>,
    pub parent_title: FieldPatch<String>,
    pub authors: FieldPatch<AuthorsDraft>,
    pub season: FieldPatch<String>,
    pub episode: FieldPatch<String>,
    pub release_date: FieldPatch<String>,
    pub runtime: FieldPatch<String>,
    pub vote_average: FieldPatch<String>,
    pub poster_path: FieldPatch<String>,
    pub encoding: ItemEditEncoding,
}

impl ItemEditInput {
    pub fn form() -> Self {
        Self {
            encoding: ItemEditEncoding::Form,
            ..Self::default()
        }
    }

    pub fn json() -> Self {
        Self {
            encoding: ItemEditEncoding::Json,
            ..Self::default()
        }
    }
}

impl Default for ItemEditInput {
    fn default() -> Self {
        Self {
            title: FieldPatch::Keep,
            parent_title: FieldPatch::Keep,
            authors: FieldPatch::Keep,
            season: FieldPatch::Keep,
            episode: FieldPatch::Keep,
            release_date: FieldPatch::Keep,
            runtime: FieldPatch::Keep,
            vote_average: FieldPatch::Keep,
            poster_path: FieldPatch::Keep,
            encoding: ItemEditEncoding::Form,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemEditFailure {
    Validation(&'static str, Option<ItemInvalidField>),
    NotFound,
    Internal,
}

impl ItemEditFailure {
    pub fn code(self) -> &'static str {
        match self {
            Self::Validation(_, _) => "validation_error",
            Self::NotFound => "not_found",
            Self::Internal => "internal_error",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Validation(message, _) => message,
            Self::NotFound => "Watchlist item not found.",
            Self::Internal => "Failed to save changes. Please try again.",
        }
    }

    pub(super) fn invalid_field(self) -> Option<ItemInvalidField> {
        match self {
            Self::Validation(_, field) => field,
            Self::NotFound | Self::Internal => None,
        }
    }
}

#[derive(Debug)]
pub struct ItemEditRejection {
    pub failure: ItemEditFailure,
    pub form: Box<ItemEditForm>,
}

impl ItemEditRejection {
    pub fn missing(watchlist_id: i64, item_id: i64) -> Self {
        Self {
            failure: ItemEditFailure::NotFound,
            form: Box::new(ItemEditForm::missing(watchlist_id, item_id)),
        }
    }
}

pub fn submit(
    item: &WatchlistItem,
    input: &ItemEditInput,
) -> Result<WatchlistItemChanges, ItemEditRejection> {
    parse::parse_changes(item, input).map_err(|failure| rejected(item, input, failure))
}

pub fn rejected(
    item: &WatchlistItem,
    input: &ItemEditInput,
    failure: ItemEditFailure,
) -> ItemEditRejection {
    ItemEditRejection {
        failure,
        form: Box::new(parse::retained_form(item, input, failure)),
    }
}

pub fn preview_url_for(poster_path: &str) -> Option<String> {
    PosterPath::parse(poster_path)
        .ok()
        .map(|parsed| parsed.preview_url())
}
