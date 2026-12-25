use janus_v2::FieldPatch;
use janus_v2::MediaType;
use janus_v2::WatchlistItem;
use janus_v2::item_dialog::{
    AuthorsDraft, ItemEditEncoding, ItemEditFailure, ItemEditForm, ItemEditInput, ItemEditRejection, ItemInvalidField,
    MediaEditSpec, WatchlistItemChanges, rejected, submit,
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
    submit(&stored_item(), input)
}

#[test]
fn media_edit_spec_covers_all_media_types() {
    let cases = [
        (MediaType::Movie, "Movie", None, false, false, None, "Release date", true, true, "Poster image"),
        (
            MediaType::Episode,
            "Episode",
            Some("Show"),
            false,
            true,
            Some("Episode"),
            "Air date",
            true,
            true,
            "Poster image",
        ),
        (MediaType::Book, "Book", None, true, false, None, "Published date", false, true, "Cover image"),
        (MediaType::Game, "Game", None, false, false, None, "Release date", false, true, "Cover image"),
        (
            MediaType::Comic,
            "Comic",
            Some("Series"),
            false,
            false,
            Some("Issue number"),
            "Cover date",
            false,
            false,
            "Cover image",
        ),
        (
            MediaType::Anime,
            "Anime",
            Some("Series"),
            false,
            true,
            Some("Episode"),
            "Release date",
            true,
            true,
            "Poster image",
        ),
        (
            MediaType::Manga,
            "Manga",
            Some("Series"),
            true,
            false,
            Some("Chapter / volume"),
            "Release date",
            false,
            true,
            "Cover image",
        ),
    ];
    for (media_type, label, parent, authors, season, episode, release, runtime, rating, poster) in cases {
        let spec = MediaEditSpec::for_media_type(media_type);
        assert_eq!(spec.media_label, label, "{media_type:?}");
        assert_eq!(spec.parent_title_label, parent, "{media_type:?}");
        assert_eq!((spec.authors, spec.season), (authors, season), "{media_type:?}");
        assert_eq!(spec.episode_label, episode, "{media_type:?}");
        assert_eq!(spec.release_date_label, release, "{media_type:?}");
        assert_eq!((spec.runtime, spec.rating), (runtime, rating), "{media_type:?}");
        assert_eq!(spec.poster_label, poster, "{media_type:?}");
    }
}

#[test]
fn for_item_preview_url_follows_the_poster_shape() {
    for (label, poster_path, preview) in [
        ("provider path", Some("/stored-poster.jpg"), Some("https://image.tmdb.org/t/p/w500/stored-poster.jpg")),
        ("https url", Some("https://images.example.com/custom.jpg"), Some("https://images.example.com/custom.jpg")),
        ("http url", Some("http://insecure.example.com/poster.jpg"), None),
    ] {
        let mut item = stored_item();
        item.poster_path = poster_path.map(str::to_owned);
        assert_eq!(ItemEditForm::for_item(&item).poster_preview_url.as_deref(), preview, "{label}");
    }
}

#[test]
fn invalid_metadata_fields_and_unsafe_poster_retain_draft() {
    assert!(
        submit_edit(&ItemEditInput {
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
        .is_ok()
    );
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

    let bad_season = submit_edit(&ItemEditInput {
        parent_title: text("Severance"),
        season: text("abc"),
        episode: text("1"),
        ..ItemEditInput::form()
    })
    .unwrap_err();
    assert!(bad_season.form.season_invalid());
    assert_eq!((bad_season.form.parent_title.as_str(), bad_season.form.season.as_str()), ("Severance", "abc"));

    let bad_runtime = submit_edit(&ItemEditInput { runtime: text("0"), ..ItemEditInput::form() }).unwrap_err();
    assert!(bad_runtime.form.runtime_invalid());

    let bad_rating = submit_edit(&ItemEditInput { vote_average: text("10.5"), ..ItemEditInput::form() }).unwrap_err();
    assert!(bad_rating.form.vote_average_invalid());

    let bad_authors = submit_edit(&ItemEditInput {
        authors: FieldPatch::Replace(AuthorsDraft::List(vec![])),
        ..ItemEditInput::json()
    })
    .unwrap_err();
    assert!(bad_authors.form.authors_invalid());

    let bad_date = submit_edit(&ItemEditInput { release_date: text(""), ..ItemEditInput::json() }).unwrap_err();
    assert!(bad_date.form.release_date_invalid());

    let bad_poster = submit_edit(&ItemEditInput {
        title: text("Draft title"),
        release_date: text("2025"),
        poster_path: text("http://images.example.com/poster.jpg"),
        ..ItemEditInput::form()
    })
    .unwrap_err();
    assert_eq!(bad_poster.failure.code(), "validation_error");
    assert!(bad_poster.form.poster_invalid() && !bad_poster.form.title_invalid());
    assert_eq!(bad_poster.form.title, "Draft title");
    assert_eq!(bad_poster.form.poster_preview_url, None);

    for (title, encoding) in [(text("   "), ItemEditEncoding::Form), (FieldPatch::Clear, ItemEditEncoding::Json)] {
        let rejection = submit_edit(&ItemEditInput { title, encoding, ..ItemEditInput::default() }).unwrap_err();
        assert_eq!(rejection.failure, ItemEditFailure::Validation("Title is required.", Some(ItemInvalidField::Title)));
        assert!(rejection.form.title_invalid());
    }

    let internal = rejected(
        &stored_item(),
        &ItemEditInput {
            title: text("Edited"),
            release_date: FieldPatch::Clear,
            poster_path: text("/replacement.jpg"),
            ..ItemEditInput::form()
        },
        ItemEditFailure::Internal,
    );
    assert_eq!(internal.failure.code(), "internal_error");
    assert_eq!(internal.form.title, "Edited");
    assert_eq!(internal.form.poster_preview_url.as_deref(), Some("https://image.tmdb.org/t/p/w500/replacement.jpg"));
}
