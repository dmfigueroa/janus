mod parse;

pub use super::item_metadata::WatchlistItemChanges;
pub use parse::MediaEditSpec;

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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ItemEditEncoding {
    #[default]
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
            Self::List(values) => values.join("\n"),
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

macro_rules! invalid_check {
    ($($method:ident => $variant:ident),+ $(,)?) => {
        $(pub fn $method(&self) -> bool { self.invalid_field == Some(ItemInvalidField::$variant) })+
    };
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
            authors: item.authors.as_deref().unwrap_or(&[]).join("\n"),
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
            error: Some(ItemEditFailure::NotFound.message().into()),
            ..Self::empty()
        }
    }

    fn empty() -> Self {
        Self {
            watchlist_id: 0,
            item_id: 0,
            action: String::new(),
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
            error: None,
            invalid_field: None,
        }
    }

    invalid_check!(
        title_invalid => Title,
        parent_title_invalid => ParentTitle,
        authors_invalid => Authors,
        season_invalid => Season,
        episode_invalid => Episode,
        release_date_invalid => ReleaseDate,
        runtime_invalid => Runtime,
        vote_average_invalid => VoteAverage,
        poster_invalid => PosterPath,
    );

    pub fn show_sequence_row(&self) -> bool {
        self.spec.season && self.spec.episode_label.is_some()
    }

    pub fn show_metrics_row(&self) -> bool {
        self.spec.runtime && self.spec.rating
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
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
        Self::default()
    }

    pub fn json() -> Self {
        Self {
            encoding: ItemEditEncoding::Json,
            ..Self::default()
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
