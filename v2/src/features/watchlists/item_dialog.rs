use super::WatchlistItem;
pub use super::item_metadata::WatchlistItemChanges;
use super::item_metadata::{FieldPatch, ItemMetadataError, ItemTitle, PosterPath, ReleaseDate};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemInvalidField {
    Title,
    ReleaseDate,
    PosterPath,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum RawField {
    #[default]
    Omitted,
    Null,
    Value(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemEditEncoding {
    Form,
    Json,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemEditForm {
    pub watchlist_id: i64,
    pub item_id: i64,
    pub action: String,
    pub item_title: String,
    pub title: String,
    pub release_date: String,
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
            item_title: item.title.clone(),
            title: item.title.clone(),
            release_date: item.release_date.clone().unwrap_or_default(),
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
            item_title: String::new(),
            title: String::new(),
            release_date: String::new(),
            poster_path: String::new(),
            poster_preview_url: None,
            error: Some(ItemEditFailure::NotFound.message().into()),
            invalid_field: None,
        }
    }

    pub fn title_invalid(&self) -> bool {
        self.invalid_field == Some(ItemInvalidField::Title)
    }

    pub fn release_date_invalid(&self) -> bool {
        self.invalid_field == Some(ItemInvalidField::ReleaseDate)
    }

    pub fn poster_invalid(&self) -> bool {
        self.invalid_field == Some(ItemInvalidField::PosterPath)
    }

    pub fn poster_preview_src(&self) -> &str {
        self.poster_preview_url.as_deref().unwrap_or("")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemEditInput {
    pub title: RawField,
    pub release_date: RawField,
    pub poster_path: RawField,
    pub encoding: ItemEditEncoding,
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

    fn invalid_field(self) -> Option<ItemInvalidField> {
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
    parse_changes(item, input).map_err(|failure| rejected(item, input, failure))
}

pub fn rejected(
    item: &WatchlistItem,
    input: &ItemEditInput,
    failure: ItemEditFailure,
) -> ItemEditRejection {
    ItemEditRejection {
        failure,
        form: Box::new(retained_form(item, input, failure)),
    }
}

fn parse_changes(
    item: &WatchlistItem,
    input: &ItemEditInput,
) -> Result<WatchlistItemChanges, ItemEditFailure> {
    let title = match &input.title {
        RawField::Omitted => None,
        RawField::Null => {
            return Err(ItemEditFailure::Validation(
                ItemMetadataError::TitleRequired.message(),
                Some(ItemInvalidField::Title),
            ));
        }
        RawField::Value(raw) => Some(ItemTitle::parse(raw).map_err(|error| {
            ItemEditFailure::Validation(error.message(), Some(ItemInvalidField::Title))
        })?),
    };

    let release_date = match &input.release_date {
        RawField::Omitted => FieldPatch::Keep,
        RawField::Null => FieldPatch::Clear,
        RawField::Value(raw) if input.encoding == ItemEditEncoding::Form && raw.is_empty() => {
            FieldPatch::Clear
        }
        RawField::Value(raw) => FieldPatch::Replace(ReleaseDate::parse(raw).map_err(|error| {
            ItemEditFailure::Validation(error.message(), Some(ItemInvalidField::ReleaseDate))
        })?),
    };

    let poster_path = match &input.poster_path {
        RawField::Omitted => FieldPatch::Keep,
        RawField::Null => FieldPatch::Clear,
        RawField::Value(raw) if input.encoding == ItemEditEncoding::Form && raw.is_empty() => {
            FieldPatch::Clear
        }
        RawField::Value(raw) => FieldPatch::Replace(PosterPath::parse(raw).map_err(|error| {
            ItemEditFailure::Validation(error.message(), Some(ItemInvalidField::PosterPath))
        })?),
    };

    WatchlistItemChanges::new(item.watchlist_id, item.id, title, release_date, poster_path)
        .map_err(|error| ItemEditFailure::Validation(error.message(), None))
}

fn retained_form(
    item: &WatchlistItem,
    input: &ItemEditInput,
    failure: ItemEditFailure,
) -> ItemEditForm {
    let title = retained_value(&input.title, &item.title);
    let release_date = retained_value(
        &input.release_date,
        item.release_date.as_deref().unwrap_or(""),
    );
    let poster_path = retained_value(
        &input.poster_path,
        item.poster_path.as_deref().unwrap_or(""),
    );
    let poster_preview_url = preview_url_for(&poster_path);

    ItemEditForm {
        watchlist_id: item.watchlist_id,
        item_id: item.id,
        action: format!("/watchlists/{}/items/{}", item.watchlist_id, item.id),
        item_title: item.title.clone(),
        title,
        release_date,
        poster_path,
        poster_preview_url,
        error: Some(failure.message().into()),
        invalid_field: failure.invalid_field(),
    }
}

fn retained_value(submitted: &RawField, stored: &str) -> String {
    match submitted {
        RawField::Omitted => stored.to_owned(),
        RawField::Null => String::new(),
        RawField::Value(value) => value.clone(),
    }
}

fn preview_url_for(poster_path: &str) -> Option<String> {
    PosterPath::parse(poster_path)
        .ok()
        .map(|parsed| parsed.preview_url())
}
