use super::{
    AuthorsDraft, ItemEditEncoding, ItemEditFailure, ItemEditForm, ItemEditInput, ItemInvalidField,
    MediaEditSpec, WatchlistItemChanges, preview_url_for,
};
use crate::features::watchlists::item_metadata::{
    EpisodeLabel, ItemAuthors, ItemFieldUpdates, ItemMetadataError, ItemTitle, ParentTitle,
    PosterPath, ReleaseDate, RuntimeMinutes, SeasonNumber, VoteAverage, format_vote_average,
};
use crate::features::watchlists::{FieldPatch, WatchlistItem};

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
            match ItemAuthors::parse_comma_separated(raw).map_err(invalid)? {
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
    let poster_path = retained_value(
        &input.poster_path,
        item.poster_path.as_deref().unwrap_or(""),
    );
    let poster_preview_url = preview_url_for(&poster_path);
    let stored_season = item
        .season
        .map(|value| value.to_string())
        .unwrap_or_default();
    let stored_runtime = item
        .runtime
        .filter(|&value| value > 0)
        .map(|value| value.to_string())
        .unwrap_or_default();
    let stored_rating = format_vote_average(item.vote_average);
    let authors = match &input.authors {
        FieldPatch::Keep => item.authors.as_deref().unwrap_or(&[]).join(", "),
        FieldPatch::Clear => String::new(),
        FieldPatch::Replace(draft) => draft.display_value(),
    };

    ItemEditForm {
        watchlist_id: item.watchlist_id,
        item_id: item.id,
        action: format!("/watchlists/{}/items/{}", item.watchlist_id, item.id),
        spec: MediaEditSpec::for_media_type(item.media_type),
        item_title: item.title.clone(),
        title: retained_value(&input.title, &item.title),
        parent_title: retained_value(
            &input.parent_title,
            item.parent_title.as_deref().unwrap_or(""),
        ),
        authors,
        season: retained_value(&input.season, &stored_season),
        episode: retained_value(&input.episode, item.episode.as_deref().unwrap_or("")),
        release_date: retained_value(
            &input.release_date,
            item.release_date.as_deref().unwrap_or(""),
        ),
        runtime: retained_value(&input.runtime, &stored_runtime),
        vote_average: retained_value(&input.vote_average, &stored_rating),
        poster_path,
        poster_preview_url,
        error: Some(failure.message().into()),
        invalid_field: failure.invalid_field(),
    }
}

fn retained_value(submitted: &FieldPatch<String>, stored: &str) -> String {
    match submitted {
        FieldPatch::Keep => stored.to_owned(),
        FieldPatch::Clear => String::new(),
        FieldPatch::Replace(value) => value.clone(),
    }
}
