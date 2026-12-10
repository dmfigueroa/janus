//! Single Condition coverage for watchlist item metadata parsers.

use janus_v2::{
    FieldPatch, ItemMetadataError, ItemTitle, PosterPath, ReleaseDate, WatchlistItemChanges,
};

#[test]
fn item_title_trims_surrounding_whitespace() {
    assert_eq!(ItemTitle::parse("  Movie  ").unwrap().into_inner(), "Movie");
}

#[test]
fn item_title_rejects_blank_values() {
    for blank in ["   ", ""] {
        assert_eq!(
            ItemTitle::parse(blank).unwrap_err(),
            ItemMetadataError::TitleRequired,
            "{blank:?}"
        );
    }
}

#[test]
fn release_date_accepts_year_only_and_valid_civil_dates() {
    for valid in ["2025", "1999", "2024-02-29", "2000-02-29", "2025-02-03"] {
        assert_eq!(ReleaseDate::parse(valid).unwrap().into_inner(), valid);
    }
}

#[test]
fn release_date_rejects_malformed_values() {
    for malformed in ["", "25", "2025-2-3", "2025/02/03", " 2025 "] {
        assert_eq!(
            ReleaseDate::parse(malformed).unwrap_err(),
            ItemMetadataError::ReleaseDateFormat,
            "{malformed}"
        );
    }
}

#[test]
fn release_date_rejects_impossible_calendar_dates() {
    for impossible in [
        "2025-02-29",
        "1900-02-29",
        "2025-04-31",
        "2025-00-10",
        "2025-13-01",
        "2025-01-00",
    ] {
        assert_eq!(
            ReleaseDate::parse(impossible).unwrap_err(),
            ItemMetadataError::ReleaseDateInvalid,
            "{impossible}"
        );
    }
}

#[test]
fn poster_path_accepts_https_urls() {
    let https = PosterPath::parse("https://images.example.com/posters/movie.jpg").unwrap();
    assert_eq!(
        https.preview_url(),
        "/img?s=w500&u=https%3A%2F%2Fimages.example.com%2Fposters%2Fmovie.jpg"
    );
    assert!(PosterPath::parse("https://images.example.com:8443/p.jpg?w=500#top").is_ok());
    assert!(PosterPath::parse("https://[::1]/poster.jpg").is_ok());
}

#[test]
fn poster_path_accepts_provider_paths() {
    let provider = PosterPath::parse("/provider/movie-poster.jpg").unwrap();
    assert_eq!(
        provider.preview_url(),
        "/img?s=w500&u=https%3A%2F%2Fimage.tmdb.org%2Ft%2Fp%2Fw500%2Fprovider%2Fmovie-poster.jpg"
    );
}

#[test]
fn poster_path_rejects_display_proxy_urls() {
    for value in [
        "/img",
        "/img?s=w500&u=https%3A%2F%2Fimage.tmdb.org%2Fx.jpg",
        "https://image.tmdb.org/img",
        "https://images.example.com/img?s=w92",
    ] {
        assert_eq!(
            PosterPath::parse(value).unwrap_err(),
            ItemMetadataError::PosterPathScheme,
            "{value}"
        );
    }
}

#[test]
fn poster_path_rejects_unsafe_schemes() {
    for bad_scheme in [
        "",
        "http://images.example.com/posters/movie.jpg",
        "data:image/png;base64,aW1hZ2U=",
        "javascript:alert(1)",
        "not-a-url",
        "https://",
        "https:///path.jpg",
        "https://images.example.com/has space.jpg",
        "https://images.example.com:99999/poster.jpg",
        "HTTPS://images.example.com/poster.jpg",
    ] {
        assert_eq!(
            PosterPath::parse(bad_scheme).unwrap_err(),
            ItemMetadataError::PosterPathScheme,
            "{bad_scheme}"
        );
    }
}

#[test]
fn poster_path_rejects_whitespace_in_provider_paths() {
    for bad_path in ["/", "/has space.jpg", "/tab\tpath.jpg"] {
        assert_eq!(
            PosterPath::parse(bad_path).unwrap_err(),
            ItemMetadataError::PosterPathSpaces,
            "{bad_path}"
        );
    }
}

#[test]
fn watchlist_item_changes_rejects_empty_patches() {
    let error =
        WatchlistItemChanges::new(1, 2, None, FieldPatch::Keep, FieldPatch::Keep).unwrap_err();
    assert_eq!(error, ItemMetadataError::NoFieldsToUpdate);
    assert_eq!(error.message(), "No fields to update.");
}
