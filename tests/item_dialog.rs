use janus_v2::Authors;
use janus_v2::FieldPatch;
use janus_v2::MediaType;
use janus_v2::WatchlistItem;
use janus_v2::item_dialog::{
    AuthorsDraft, ItemEditEncoding, ItemEditFailure, ItemEditForm, ItemEditInput,
    ItemEditRejection, ItemInvalidField, MediaEditSpec, WatchlistItemChanges, rejected, submit,
};

fn stored_item() -> WatchlistItem {
    WatchlistItem {
        id: 101,
        watchlist_id: 41,
        tmdb_id: "movie-1".into(),
        source: "tmdb".into(),
        media_type: MediaType::Movie,
        title: "Stored Movie".into(),
        parent_id: None,
        parent_title: None,
        season: None,
        episode: None,
        poster_path: Some("/stored-poster.jpg".into()),
        release_date: Some("2024-01-01".into()),
        vote_average: None,
        runtime: None,
        custom_rank: Some(7),
        is_watched: false,
        authors: None,
        added_at: "2024-01-01 00:00:00".into(),
    }
}

fn text(value: &str) -> FieldPatch<String> {
    FieldPatch::Replace(value.to_owned())
}

fn submit_edit(input: &ItemEditInput) -> Result<WatchlistItemChanges, ItemEditRejection> {
    let item = stored_item();
    submit(&item, input)
}

fn unsafe_poster_input() -> ItemEditInput {
    ItemEditInput {
        title: text("Draft title"),
        release_date: text("2025"),
        poster_path: text("http://images.example.com/poster.jpg"),
        ..ItemEditInput::form()
    }
}

fn internal_rejection() -> ItemEditRejection {
    let item = stored_item();
    rejected(
        &item,
        &ItemEditInput {
            title: text("Edited"),
            release_date: FieldPatch::Clear,
            poster_path: text("/replacement.jpg"),
            ..ItemEditInput::form()
        },
        ItemEditFailure::Internal,
    )
}

#[test]
fn for_item_posts_to_the_item_path() {
    assert_eq!(
        ItemEditForm::for_item(&stored_item()).action,
        "/watchlists/41/items/101"
    );
}

#[test]
fn media_edit_spec_covers_all_media_types() {
    let movie = MediaEditSpec::for_media_type(MediaType::Movie);
    assert_eq!(movie.media_label, "Movie");
    assert_eq!(movie.parent_title_label, None);
    assert!(!movie.authors && !movie.season && movie.episode_label.is_none());
    assert_eq!(movie.release_date_label, "Release date");
    assert!(movie.runtime && movie.rating);
    assert_eq!(movie.poster_label, "Poster image");

    let episode = MediaEditSpec::for_media_type(MediaType::Episode);
    assert_eq!(episode.media_label, "Episode");
    assert_eq!(episode.parent_title_label, Some("Show"));
    assert_eq!(episode.parent_title_placeholder, "e.g. Severance");
    assert!(!episode.authors && episode.season);
    assert_eq!(episode.episode_label, Some("Episode"));
    assert_eq!(episode.release_date_label, "Air date");
    assert!(episode.runtime && episode.rating);
    assert_eq!(episode.poster_label, "Poster image");

    let book = MediaEditSpec::for_media_type(MediaType::Book);
    assert_eq!(book.media_label, "Book");
    assert!(book.parent_title_label.is_none() && book.authors && !book.season);
    assert!(book.episode_label.is_none() && !book.runtime && book.rating);
    assert_eq!(book.release_date_label, "Published date");
    assert_eq!(book.poster_label, "Cover image");

    let game = MediaEditSpec::for_media_type(MediaType::Game);
    assert_eq!(game.media_label, "Game");
    assert!(game.parent_title_label.is_none() && !game.authors && !game.season);
    assert!(game.episode_label.is_none() && !game.runtime && game.rating);
    assert_eq!(game.release_date_label, "Release date");
    assert_eq!(game.poster_label, "Cover image");

    let comic = MediaEditSpec::for_media_type(MediaType::Comic);
    assert_eq!(comic.media_label, "Comic");
    assert_eq!(comic.parent_title_label, Some("Series"));
    assert_eq!(comic.parent_title_placeholder, "e.g. Saga");
    assert!(!comic.authors && !comic.season);
    assert_eq!(comic.episode_label, Some("Issue number"));
    assert_eq!(comic.release_date_label, "Cover date");
    assert!(!comic.runtime && !comic.rating);
    assert_eq!(comic.poster_label, "Cover image");

    let anime = MediaEditSpec::for_media_type(MediaType::Anime);
    assert_eq!(anime.media_label, "Anime");
    assert_eq!(anime.parent_title_label, Some("Series"));
    assert_eq!(anime.parent_title_placeholder, "e.g. Cowboy Bebop");
    assert!(!anime.authors && anime.season);
    assert_eq!(anime.episode_label, Some("Episode"));
    assert_eq!(anime.release_date_label, "Release date");
    assert!(anime.runtime && anime.rating);
    assert_eq!(anime.poster_label, "Poster image");

    let manga = MediaEditSpec::for_media_type(MediaType::Manga);
    assert_eq!(manga.media_label, "Manga");
    assert_eq!(manga.parent_title_label, Some("Series"));
    assert_eq!(manga.parent_title_placeholder, "e.g. Berserk");
    assert!(manga.authors && !manga.season);
    assert_eq!(manga.episode_label, Some("Chapter / volume"));
    assert_eq!(manga.release_date_label, "Release date");
    assert!(!manga.runtime && manga.rating);
    assert_eq!(manga.poster_label, "Cover image");
}

#[test]
fn for_item_formats_metadata_fields_and_row_helpers() {
    let mut episode = stored_item();
    episode.media_type = MediaType::Episode;
    episode.parent_title = Some("Severance".into());
    episode.season = Some(2);
    episode.episode = Some("4".into());
    episode.runtime = Some(48);
    episode.vote_average = Some(8.0);
    let form = ItemEditForm::for_item(&episode);
    assert_eq!(form.parent_title, "Severance");
    assert_eq!(form.season, "2");
    assert_eq!(form.episode, "4");
    assert_eq!(form.runtime, "48");
    assert_eq!(form.vote_average, "8");
    assert!(form.show_sequence_row());
    assert!(form.show_metrics_row());

    let mut book = stored_item();
    book.media_type = MediaType::Book;
    book.authors = Some(Authors(vec![
        "Asimov, Isaac".into(),
        "Brian Herbert".into(),
    ]));
    book.runtime = Some(0);
    book.vote_average = Some(0.0);
    let book_form = ItemEditForm::for_item(&book);
    assert_eq!(book_form.authors, "Asimov, Isaac\nBrian Herbert");
    assert_eq!(book_form.runtime, "");
    assert_eq!(book_form.vote_average, "");
    assert!(!book_form.show_sequence_row());
    assert!(!book_form.show_metrics_row());
}

#[test]
fn for_item_preview_url_follows_the_poster_shape() {
    let cases = [
        (
            "provider path",
            Some("/stored-poster.jpg"),
            Some("https://image.tmdb.org/t/p/w500/stored-poster.jpg"),
        ),
        (
            "https url",
            Some("https://images.example.com/custom.jpg"),
            Some("https://images.example.com/custom.jpg"),
        ),
        (
            "http url",
            Some("http://insecure.example.com/poster.jpg"),
            None,
        ),
    ];
    for (label, poster_path, preview) in cases {
        let mut item = stored_item();
        item.poster_path = poster_path.map(str::to_owned);
        assert_eq!(
            ItemEditForm::for_item(&item).poster_preview_url.as_deref(),
            preview,
            "{label}"
        );
    }
}

#[test]
fn form_encoding_accepts_a_trimmed_title_and_empty_optional_fields() {
    let changes = submit_edit(&ItemEditInput {
        title: text("  Trimmed  "),
        parent_title: text("   "),
        authors: FieldPatch::Replace(AuthorsDraft::Text(" \n  \n ".into())),
        season: text(""),
        episode: text("  "),
        release_date: text(""),
        runtime: text(""),
        vote_average: text(" "),
        poster_path: text(""),
        encoding: ItemEditEncoding::Form,
    })
    .unwrap();
    assert_eq!(changes.watchlist_id(), 41);
    assert_eq!(changes.item_id(), 101);
}

#[test]
fn json_encoding_rejects_an_empty_release_date() {
    let rejection = submit_edit(&ItemEditInput {
        release_date: text(""),
        ..ItemEditInput::json()
    })
    .unwrap_err();
    assert_eq!(
        rejection.failure,
        ItemEditFailure::Validation(
            "Release date must be YYYY or YYYY-MM-DD.",
            Some(ItemInvalidField::ReleaseDate),
        )
    );
    assert!(rejection.form.release_date_invalid());
}

#[test]
fn json_encoding_rejects_an_empty_poster_path() {
    let rejection = submit_edit(&ItemEditInput {
        poster_path: text(""),
        ..ItemEditInput::json()
    })
    .unwrap_err();
    assert_eq!(
        rejection.failure,
        ItemEditFailure::Validation(
            "Poster image must be an HTTPS URL or a provider path beginning with /.",
            Some(ItemInvalidField::PosterPath),
        )
    );
    assert!(rejection.form.poster_invalid());
}

#[test]
fn json_encoding_accepts_null_optional_fields_and_valid_metadata() {
    assert!(
        submit_edit(&ItemEditInput {
            release_date: FieldPatch::Clear,
            poster_path: FieldPatch::Clear,
            parent_title: FieldPatch::Clear,
            authors: FieldPatch::Clear,
            season: FieldPatch::Clear,
            episode: FieldPatch::Clear,
            runtime: FieldPatch::Clear,
            vote_average: FieldPatch::Clear,
            ..ItemEditInput::json()
        })
        .is_ok()
    );
    assert!(
        submit_edit(&ItemEditInput {
            parent_title: text("Severance"),
            authors: FieldPatch::Replace(AuthorsDraft::List(vec!["Frank Herbert".into()])),
            season: text("2"),
            episode: text("1"),
            runtime: text("55"),
            vote_average: text("8.7"),
            ..ItemEditInput::json()
        })
        .is_ok()
    );
}

#[test]
fn invalid_metadata_fields_retain_draft_and_mark_exact_field() {
    let bad_season = submit_edit(&ItemEditInput {
        parent_title: text("Severance"),
        season: text("abc"),
        episode: text("1"),
        ..ItemEditInput::form()
    })
    .unwrap_err();
    assert!(bad_season.form.season_invalid());
    assert_eq!(bad_season.form.parent_title, "Severance");
    assert_eq!(bad_season.form.season, "abc");
    assert_eq!(bad_season.form.episode, "1");

    let bad_runtime = submit_edit(&ItemEditInput {
        runtime: text("0"),
        vote_average: text("8.5"),
        ..ItemEditInput::form()
    })
    .unwrap_err();
    assert!(bad_runtime.form.runtime_invalid());
    assert_eq!(bad_runtime.form.runtime, "0");
    assert_eq!(bad_runtime.form.vote_average, "8.5");

    let bad_rating = submit_edit(&ItemEditInput {
        vote_average: text("10.5"),
        ..ItemEditInput::form()
    })
    .unwrap_err();
    assert!(bad_rating.form.vote_average_invalid());
    assert_eq!(bad_rating.form.vote_average, "10.5");

    let bad_authors = submit_edit(&ItemEditInput {
        authors: FieldPatch::Replace(AuthorsDraft::List(vec![])),
        ..ItemEditInput::json()
    })
    .unwrap_err();
    assert!(bad_authors.form.authors_invalid());
    assert_eq!(bad_authors.form.authors, "");

    let bad_parent = submit_edit(&ItemEditInput {
        parent_title: text(""),
        ..ItemEditInput::json()
    })
    .unwrap_err();
    assert!(bad_parent.form.parent_title_invalid());

    let bad_episode = submit_edit(&ItemEditInput {
        episode: text(""),
        ..ItemEditInput::json()
    })
    .unwrap_err();
    assert!(bad_episode.form.episode_invalid());
}

#[test]
fn unsafe_poster_is_a_validation_error() {
    let rejection = submit_edit(&unsafe_poster_input()).unwrap_err();
    assert_eq!(rejection.failure.code(), "validation_error");
    assert!(rejection.form.poster_invalid());
    assert!(!rejection.form.title_invalid());
}

#[test]
fn unsafe_poster_rejection_preserves_the_submitted_draft() {
    let rejection = submit_edit(&unsafe_poster_input()).unwrap_err();
    assert_eq!(rejection.form.title, "Draft title");
    assert_eq!(rejection.form.release_date, "2025");
    assert_eq!(
        rejection.form.poster_path,
        "http://images.example.com/poster.jpg"
    );
}

#[test]
fn unsafe_poster_rejection_omits_the_preview() {
    let rejection = submit_edit(&unsafe_poster_input()).unwrap_err();
    assert_eq!(rejection.form.poster_preview_url, None);
}

#[test]
fn rejects_an_empty_patch() {
    let rejection = submit_edit(&ItemEditInput::json()).unwrap_err();
    assert_eq!(
        rejection.failure,
        ItemEditFailure::Validation("No fields to update.", None)
    );
}

#[test]
fn rejects_blank_and_null_titles() {
    let cases = [
        ("blank", text("   "), ItemEditEncoding::Form, "   "),
        ("null", FieldPatch::Clear, ItemEditEncoding::Json, ""),
    ];
    for (label, title, encoding, retained) in cases {
        let rejection = submit_edit(&ItemEditInput {
            title,
            encoding,
            ..ItemEditInput::default()
        })
        .unwrap_err();
        assert_eq!(
            rejection.failure,
            ItemEditFailure::Validation("Title is required.", Some(ItemInvalidField::Title)),
            "{label}"
        );
        assert_eq!(rejection.form.title, retained, "{label}");
        assert!(rejection.form.title_invalid(), "{label}");
    }
}

#[test]
fn internal_rejection_matches_the_v1_error() {
    let rejection = internal_rejection();
    assert_eq!(rejection.failure.code(), "internal_error");
    assert_eq!(
        rejection.form.error.as_deref(),
        Some("Failed to save changes. Please try again.")
    );
}

#[test]
fn internal_rejection_retains_the_submitted_draft() {
    let rejection = internal_rejection();
    assert_eq!(rejection.form.title, "Edited");
    assert_eq!(rejection.form.release_date, "");
    assert_eq!(rejection.form.poster_path, "/replacement.jpg");
    assert_eq!(
        rejection.form.poster_preview_url.as_deref(),
        Some("https://image.tmdb.org/t/p/w500/replacement.jpg")
    );
}
