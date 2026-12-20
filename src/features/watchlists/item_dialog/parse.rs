use super::{
    AuthorsDraft, ItemEditEncoding, ItemEditFailure, ItemEditForm, ItemEditInput, ItemInvalidField,
    WatchlistItemChanges, preview_url_for,
};
use crate::features::watchlists::item_metadata::{
    EpisodeLabel, ItemAuthors, ItemFieldUpdates, ItemMetadataError, ItemTitle, ParentTitle,
    PosterPath, ReleaseDate, RuntimeMinutes, SeasonNumber, VoteAverage,
};
use crate::features::watchlists::{FieldPatch, MediaType, WatchlistItem};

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

impl MediaEditSpec {
    pub fn for_media_type(media_type: MediaType) -> Self {
        let (media_label, parent, episode, release_date_label, flags, poster_label) =
            match media_type {
                MediaType::Movie => (
                    "Movie",
                    None,
                    None,
                    "Release date",
                    (false, false, true, true),
                    "Poster image",
                ),
                MediaType::Episode => (
                    "Episode",
                    Some(("Show", "e.g. Severance")),
                    Some(("Episode", "e.g. 1")),
                    "Air date",
                    (false, true, true, true),
                    "Poster image",
                ),
                MediaType::Book => (
                    "Book",
                    None,
                    None,
                    "Published date",
                    (true, false, false, true),
                    "Cover image",
                ),
                MediaType::Game => (
                    "Game",
                    None,
                    None,
                    "Release date",
                    (false, false, false, true),
                    "Cover image",
                ),
                MediaType::Comic => (
                    "Comic",
                    Some(("Series", "e.g. Saga")),
                    Some(("Issue number", "e.g. 1")),
                    "Cover date",
                    (false, false, false, false),
                    "Cover image",
                ),
                MediaType::Anime => (
                    "Anime",
                    Some(("Series", "e.g. Cowboy Bebop")),
                    Some(("Episode", "e.g. 1")),
                    "Release date",
                    (false, true, true, true),
                    "Poster image",
                ),
                MediaType::Manga => (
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
            authors: flags.0,
            season: flags.1,
            episode_label: episode.map(|(label, _)| label),
            episode_placeholder: episode.map_or("", |(_, hint)| hint),
            release_date_label,
            runtime: flags.2,
            rating: flags.3,
            poster_label,
        }
    }
}

pub(super) fn parse_changes(
    item: &WatchlistItem,
    input: &ItemEditInput,
) -> Result<WatchlistItemChanges, ItemEditFailure> {
    let title = match &input.title {
        FieldPatch::Keep => None,
        FieldPatch::Clear => {
            return Err(ItemEditFailure::Validation(
                ItemMetadataError::TitleRequired.message(),
                Some(ItemInvalidField::Title),
            ));
        }
        FieldPatch::Replace(raw) => Some(ItemTitle::parse(raw).map_err(|error| {
            ItemEditFailure::Validation(error.message(), Some(ItemInvalidField::Title))
        })?),
    };
    let updates = ItemFieldUpdates {
        title,
        parent_title: parse_optional(
            &input.parent_title,
            input.encoding,
            ItemInvalidField::ParentTitle,
            ParentTitle::parse,
        )?,
        authors: parse_authors(&input.authors, input.encoding)?,
        season: parse_optional(
            &input.season,
            input.encoding,
            ItemInvalidField::Season,
            SeasonNumber::parse_str,
        )?,
        episode: parse_optional(
            &input.episode,
            input.encoding,
            ItemInvalidField::Episode,
            EpisodeLabel::parse,
        )?,
        release_date: parse_optional(
            &input.release_date,
            input.encoding,
            ItemInvalidField::ReleaseDate,
            ReleaseDate::parse,
        )?,
        runtime: parse_optional(
            &input.runtime,
            input.encoding,
            ItemInvalidField::Runtime,
            RuntimeMinutes::parse_str,
        )?,
        vote_average: parse_optional(
            &input.vote_average,
            input.encoding,
            ItemInvalidField::VoteAverage,
            VoteAverage::parse_str,
        )?,
        poster_path: parse_optional(
            &input.poster_path,
            input.encoding,
            ItemInvalidField::PosterPath,
            PosterPath::parse,
        )?,
    };
    WatchlistItemChanges::new(item.watchlist_id, item.id, updates)
        .map_err(|error| ItemEditFailure::Validation(error.message(), None))
}

fn parse_optional<T>(
    field: &FieldPatch<String>,
    encoding: ItemEditEncoding,
    invalid_field: ItemInvalidField,
    parse: impl FnOnce(&str) -> Result<T, ItemMetadataError>,
) -> Result<FieldPatch<T>, ItemEditFailure> {
    match field.as_ref() {
        FieldPatch::Replace(value)
            if encoding == ItemEditEncoding::Form && value.trim().is_empty() =>
        {
            Ok(FieldPatch::Clear)
        }
        field => field.try_map(|value| {
            parse(value)
                .map_err(|error| ItemEditFailure::Validation(error.message(), Some(invalid_field)))
        }),
    }
}

fn parse_authors(
    field: &FieldPatch<AuthorsDraft>,
    encoding: ItemEditEncoding,
) -> Result<FieldPatch<ItemAuthors>, ItemEditFailure> {
    let invalid = |error: ItemMetadataError| {
        ItemEditFailure::Validation(error.message(), Some(ItemInvalidField::Authors))
    };
    match field {
        FieldPatch::Keep => Ok(FieldPatch::Keep),
        FieldPatch::Clear => Ok(FieldPatch::Clear),
        FieldPatch::Replace(AuthorsDraft::Text(raw)) => {
            match ItemAuthors::parse_lines(raw).map_err(invalid)? {
                Some(authors) => Ok(FieldPatch::Replace(authors)),
                None if encoding == ItemEditEncoding::Form => Ok(FieldPatch::Clear),
                None => Err(invalid(ItemMetadataError::AuthorsEmpty)),
            }
        }
        FieldPatch::Replace(AuthorsDraft::List(values)) => ItemAuthors::parse_list(values.clone())
            .map(FieldPatch::Replace)
            .map_err(invalid),
    }
}

pub(super) fn retained_form(
    item: &WatchlistItem,
    input: &ItemEditInput,
    failure: ItemEditFailure,
) -> ItemEditForm {
    let mut form = ItemEditForm::for_item(item);
    apply_retained(&input.title, &mut form.title);
    apply_retained(&input.parent_title, &mut form.parent_title);
    match &input.authors {
        FieldPatch::Keep => {}
        FieldPatch::Clear => form.authors.clear(),
        FieldPatch::Replace(draft) => form.authors = draft.display_value(),
    }
    apply_retained(&input.season, &mut form.season);
    apply_retained(&input.episode, &mut form.episode);
    apply_retained(&input.release_date, &mut form.release_date);
    apply_retained(&input.runtime, &mut form.runtime);
    apply_retained(&input.vote_average, &mut form.vote_average);
    apply_retained(&input.poster_path, &mut form.poster_path);
    form.poster_preview_url = preview_url_for(&form.poster_path);
    form.error = Some(failure.message().into());
    form.invalid_field = failure.invalid_field();
    form
}

fn apply_retained(submitted: &FieldPatch<String>, slot: &mut String) {
    match submitted {
        FieldPatch::Keep => {}
        FieldPatch::Clear => slot.clear(),
        FieldPatch::Replace(value) => *slot = value.clone(),
    }
}
