use janus_v2::FieldPatch;
use janus_v2::MediaType;
use janus_v2::WatchlistItem;
use janus_v2::item_dialog::{
    ItemEditEncoding, ItemEditFailure, ItemEditForm, ItemEditInput, ItemEditRejection,
    ItemInvalidField, WatchlistItemChanges, rejected, submit,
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
        encoding: ItemEditEncoding::Form,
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
            encoding: ItemEditEncoding::Form,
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
fn for_item_preview_url_follows_the_poster_shape() {
    let cases = [
        (
            "provider path",
            Some("/stored-poster.jpg"),
            Some("/img?s=w500&u=https%3A%2F%2Fimage.tmdb.org%2Ft%2Fp%2Fw500%2Fstored-poster.jpg"),
        ),
        (
            "https url",
            Some("https://images.example.com/custom.jpg"),
            Some("/img?s=w500&u=https%3A%2F%2Fimages.example.com%2Fcustom.jpg"),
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
        release_date: text(""),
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
        title: FieldPatch::Keep,
        release_date: text(""),
        poster_path: FieldPatch::Keep,
        encoding: ItemEditEncoding::Json,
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
        title: FieldPatch::Keep,
        release_date: FieldPatch::Keep,
        poster_path: text(""),
        encoding: ItemEditEncoding::Json,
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
fn json_encoding_accepts_null_release_date_and_poster() {
    assert!(
        submit_edit(&ItemEditInput {
            title: FieldPatch::Keep,
            release_date: FieldPatch::Clear,
            poster_path: FieldPatch::Clear,
            encoding: ItemEditEncoding::Json,
        })
        .is_ok()
    );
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
    let rejection = submit_edit(&ItemEditInput {
        title: FieldPatch::Keep,
        release_date: FieldPatch::Keep,
        poster_path: FieldPatch::Keep,
        encoding: ItemEditEncoding::Json,
    })
    .unwrap_err();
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
            release_date: FieldPatch::Keep,
            poster_path: FieldPatch::Keep,
            encoding,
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
        Some("/img?s=w500&u=https%3A%2F%2Fimage.tmdb.org%2Ft%2Fp%2Fw500%2Freplacement.jpg")
    );
}
