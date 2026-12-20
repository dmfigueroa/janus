pub use super::item_metadata::WatchlistItemChanges;
use super::item_metadata::{
    EpisodeLabel, ItemAuthors, ItemFieldUpdates, ItemMetadataError, ItemTitle, ParentTitle, PosterPath, ReleaseDate,
    RuntimeMinutes, SeasonNumber, VoteAverage, format_vote_average,
};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MediaEditSpec {
    pub media_label: &'static str,
    pub parent_title_label: Option<&'static str>,
    pub parent_title_placeholder: &'static str,
    pub authors: bool,
    pub season: bool,
    pub episode_label: Option<&'static str>,
    pub episode_placeholder: &'static str,
    pub release_date_label: &'static str,
    pub runtime: bool,
    pub rating: bool,
    pub poster_label: &'static str,
}

impl Default for MediaEditSpec {
    fn default() -> Self {
        Self::for_media_type(MediaType::Movie)
    }
}

impl MediaEditSpec {
    pub fn for_media_type(media_type: MediaType) -> Self {
        use MediaType::*;
        let (media_label, parent, episode, release_date_label, (authors, season, runtime, rating), poster_label) =
            match media_type {
                Movie => ("Movie", None, None, "Release date", (false, false, true, true), "Poster image"),
                Episode => (
                    "Episode",
                    Some(("Show", "e.g. Severance")),
                    Some(("Episode", "e.g. 1")),
                    "Air date",
                    (false, true, true, true),
                    "Poster image",
                ),
                Book => ("Book", None, None, "Published date", (true, false, false, true), "Cover image"),
                Game => ("Game", None, None, "Release date", (false, false, false, true), "Cover image"),
                Comic => (
                    "Comic",
                    Some(("Series", "e.g. Saga")),
                    Some(("Issue number", "e.g. 1")),
                    "Cover date",
                    (false, false, false, false),
                    "Cover image",
                ),
                Anime => (
                    "Anime",
                    Some(("Series", "e.g. Cowboy Bebop")),
                    Some(("Episode", "e.g. 1")),
                    "Release date",
                    (false, true, true, true),
                    "Poster image",
                ),
                Manga => (
                    "Manga",
                    Some(("Series", "e.g. Berserk")),
                    Some(("Chapter / volume", "e.g. 1")),
                    "Release date",
                    (true, false, false, true),
                    "Cover image",
                ),
            };
        Self {
            media_label,
            parent_title_label: parent.map(|(label, _)| label),
            parent_title_placeholder: parent.map_or("", |(_, hint)| hint),
            authors,
            season,
            episode_label: episode.map(|(label, _)| label),
            episode_placeholder: episode.map_or("", |(_, hint)| hint),
            release_date_label,
            runtime,
            rating,
            poster_label,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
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
    ($($method:ident => $variant:ident),+ $(,)?) => { $(pub fn $method(&self) -> bool { self.invalid_field == Some(ItemInvalidField::$variant) })+ };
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
            season: item.season.map(|value| value.to_string()).unwrap_or_default(),
            episode: item.episode.clone().unwrap_or_default(),
            release_date: item.release_date.clone().unwrap_or_default(),
            runtime: item.runtime.filter(|&value| value > 0).map(|value| value.to_string()).unwrap_or_default(),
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
            error: Some(ItemEditFailure::NotFound.message().into()),
            ..Self::default()
        }
    }

    invalid_check!(

        title_invalid => Title, parent_title_invalid => ParentTitle, authors_invalid => Authors,

        season_invalid => Season, episode_invalid => Episode, release_date_invalid => ReleaseDate,

        runtime_invalid => Runtime, vote_average_invalid => VoteAverage, poster_invalid => PosterPath,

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
        Self { encoding: ItemEditEncoding::Json, ..Self::default() }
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
        Self { failure: ItemEditFailure::NotFound, form: Box::new(ItemEditForm::missing(watchlist_id, item_id)) }
    }
}

pub fn submit(item: &WatchlistItem, input: &ItemEditInput) -> Result<WatchlistItemChanges, ItemEditRejection> {
    parse_changes(item, input).map_err(|failure| rejected(item, input, failure))
}

pub fn rejected(item: &WatchlistItem, input: &ItemEditInput, failure: ItemEditFailure) -> ItemEditRejection {
    let mut form = ItemEditForm::for_item(item);
    for (patch, slot) in [
        (&input.title, &mut form.title),
        (&input.parent_title, &mut form.parent_title),
        (&input.season, &mut form.season),
        (&input.episode, &mut form.episode),
        (&input.release_date, &mut form.release_date),
        (&input.runtime, &mut form.runtime),
        (&input.vote_average, &mut form.vote_average),
        (&input.poster_path, &mut form.poster_path),
    ] {
        match patch {
            FieldPatch::Keep => {}
            FieldPatch::Clear => slot.clear(),
            FieldPatch::Replace(value) => *slot = value.clone(),
        }
    }
    match &input.authors {
        FieldPatch::Keep => {}
        FieldPatch::Clear => form.authors.clear(),
        FieldPatch::Replace(draft) => form.authors = draft.display_value(),
    }
    form.poster_preview_url = preview_url_for(&form.poster_path);
    form.error = Some(failure.message().into());
    form.invalid_field = failure.invalid_field();
    ItemEditRejection { failure, form: Box::new(form) }
}

pub fn preview_url_for(poster_path: &str) -> Option<String> {
    PosterPath::parse(poster_path).ok().map(|poster| poster.preview_url())
}

fn parse_changes(item: &WatchlistItem, input: &ItemEditInput) -> Result<WatchlistItemChanges, ItemEditFailure> {
    let title = match &input.title {
        FieldPatch::Keep => None,
        FieldPatch::Clear => {
            return Err(ItemEditFailure::Validation(
                ItemMetadataError::TitleRequired.message(),
                Some(ItemInvalidField::Title),
            ));
        }
        FieldPatch::Replace(raw) => Some(
            ItemTitle::parse(raw)
                .map_err(|error| ItemEditFailure::Validation(error.message(), Some(ItemInvalidField::Title)))?,
        ),
    };
    let encoding = input.encoding;
    let updates = ItemFieldUpdates {
        title,
        parent_title: parse_opt(&input.parent_title, encoding, ItemInvalidField::ParentTitle, ParentTitle::parse)?,
        authors: parse_authors(&input.authors, encoding)?,
        season: parse_opt(&input.season, encoding, ItemInvalidField::Season, SeasonNumber::parse_str)?,
        episode: parse_opt(&input.episode, encoding, ItemInvalidField::Episode, EpisodeLabel::parse)?,
        release_date: parse_opt(&input.release_date, encoding, ItemInvalidField::ReleaseDate, ReleaseDate::parse)?,
        runtime: parse_opt(&input.runtime, encoding, ItemInvalidField::Runtime, RuntimeMinutes::parse_str)?,
        vote_average: parse_opt(&input.vote_average, encoding, ItemInvalidField::VoteAverage, VoteAverage::parse_str)?,
        poster_path: parse_opt(&input.poster_path, encoding, ItemInvalidField::PosterPath, PosterPath::parse)?,
    };
    WatchlistItemChanges::new(item.watchlist_id, item.id, updates)
        .map_err(|error| ItemEditFailure::Validation(error.message(), None))
}

fn parse_opt<T>(
    field: &FieldPatch<String>,

    encoding: ItemEditEncoding,

    invalid_field: ItemInvalidField,

    parse: impl FnOnce(&str) -> Result<T, ItemMetadataError>,
) -> Result<FieldPatch<T>, ItemEditFailure> {
    match field.as_ref() {
        FieldPatch::Replace(value) if encoding == ItemEditEncoding::Form && value.trim().is_empty() => {
            Ok(FieldPatch::Clear)
        }
        field => field.try_map(|value| {
            parse(value).map_err(|error| ItemEditFailure::Validation(error.message(), Some(invalid_field)))
        }),
    }
}

fn parse_authors(
    field: &FieldPatch<AuthorsDraft>,

    encoding: ItemEditEncoding,
) -> Result<FieldPatch<ItemAuthors>, ItemEditFailure> {
    let invalid =
        |error: ItemMetadataError| ItemEditFailure::Validation(error.message(), Some(ItemInvalidField::Authors));
    match field {
        FieldPatch::Keep => Ok(FieldPatch::Keep),
        FieldPatch::Clear => Ok(FieldPatch::Clear),
        FieldPatch::Replace(AuthorsDraft::Text(raw)) => match ItemAuthors::parse_lines(raw).map_err(invalid)? {
            Some(authors) => Ok(FieldPatch::Replace(authors)),
            None if encoding == ItemEditEncoding::Form => Ok(FieldPatch::Clear),
            None => Err(invalid(ItemMetadataError::AuthorsEmpty)),
        },
        FieldPatch::Replace(AuthorsDraft::List(values)) => {
            ItemAuthors::parse_list(values.clone()).map(FieldPatch::Replace).map_err(invalid)
        }
    }
}
