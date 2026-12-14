//! Single Condition coverage for watchlist item metadata parsers.

use janus_v2::{
    EpisodeLabel, FieldPatch, ItemAuthors, ItemFieldUpdates, ItemMetadataError, ItemTitle,
    ParentTitle, PosterPath, ReleaseDate, RuntimeMinutes, SeasonNumber, VoteAverage,
    WatchlistItemChanges, format_vote_average,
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
fn parent_title_trims_and_validates_bounds() {
    assert_eq!(
        ParentTitle::parse("  Severance  ").unwrap().into_inner(),
        "Severance"
    );
    for blank in ["", "   "] {
        assert_eq!(
            ParentTitle::parse(blank).unwrap_err(),
            ItemMetadataError::ParentTitleBlank,
            "{blank:?}"
        );
    }
    let too_long = "a".repeat(251);
    assert_eq!(
        ParentTitle::parse(&too_long).unwrap_err(),
        ItemMetadataError::ParentTitleTooLong
    );
}

#[test]
fn item_authors_parse_list_trims_and_enforces_limits() {
    let authors =
        ItemAuthors::parse_list(vec!["  Frank Herbert ".into(), "Neil Gaiman".into()]).unwrap();
    assert_eq!(authors.as_slice(), &["Frank Herbert", "Neil Gaiman"]);
    assert_eq!(
        ItemAuthors::parse_list(vec![]).unwrap_err(),
        ItemMetadataError::AuthorsEmpty
    );
    assert_eq!(
        ItemAuthors::parse_list(vec!["Valid".into(), "   ".into()]).unwrap_err(),
        ItemMetadataError::AuthorBlank
    );
    assert_eq!(
        ItemAuthors::parse_list(vec!["Asimov\nIsaac".into()]).unwrap_err(),
        ItemMetadataError::AuthorLineBreak
    );
    assert_eq!(
        ItemAuthors::parse_list(vec!["Author".into(); 51]).unwrap_err(),
        ItemMetadataError::TooManyAuthors
    );
    assert_eq!(
        ItemAuthors::parse_list(vec!["x".repeat(121)]).unwrap_err(),
        ItemMetadataError::AuthorTooLong
    );
}

#[test]
fn item_authors_parse_lines_preserves_commas_and_drops_blank_lines() {
    assert_eq!(ItemAuthors::parse_lines("").unwrap(), None);
    assert_eq!(ItemAuthors::parse_lines(" \n\r\n  ").unwrap(), None);
    let parsed = ItemAuthors::parse_lines(" Asimov, Isaac \r\n\n Martin Luther King, Jr. \n")
        .unwrap()
        .unwrap();
    assert_eq!(
        parsed.as_slice(),
        &["Asimov, Isaac", "Martin Luther King, Jr."]
    );
    let too_long = "x".repeat(121);
    assert_eq!(
        ItemAuthors::parse_lines(&too_long).unwrap_err(),
        ItemMetadataError::AuthorTooLong
    );
}

#[test]
fn season_number_validates_range_and_strings() {
    for valid in [0, 1, 9999] {
        assert_eq!(SeasonNumber::parse_i64(valid).unwrap().into_inner(), valid);
    }
    assert_eq!(SeasonNumber::parse_str("  2  ").unwrap().into_inner(), 2);
    for invalid in [-1, 10_000] {
        assert_eq!(
            SeasonNumber::parse_i64(invalid).unwrap_err(),
            ItemMetadataError::SeasonInvalid
        );
    }
    for invalid in ["", "   ", "-1", "10000", "1.5", "abc"] {
        assert_eq!(
            SeasonNumber::parse_str(invalid).unwrap_err(),
            ItemMetadataError::SeasonInvalid,
            "{invalid:?}"
        );
    }
}

#[test]
fn episode_label_trims_and_validates_bounds() {
    assert_eq!(EpisodeLabel::parse("  12  ").unwrap().into_inner(), "12");
    assert_eq!(EpisodeLabel::parse("Special").unwrap().as_str(), "Special");
    for blank in ["", "   "] {
        assert_eq!(
            EpisodeLabel::parse(blank).unwrap_err(),
            ItemMetadataError::EpisodeBlank,
            "{blank:?}"
        );
    }
    assert_eq!(
        EpisodeLabel::parse(&"1".repeat(51)).unwrap_err(),
        ItemMetadataError::EpisodeTooLong
    );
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
fn runtime_minutes_validates_positive_whole_numbers() {
    for valid in [1, 45, 100_000] {
        assert_eq!(
            RuntimeMinutes::parse_i64(valid).unwrap().into_inner(),
            valid
        );
    }
    assert_eq!(
        RuntimeMinutes::parse_str("  128 ").unwrap().into_inner(),
        128
    );
    for invalid in [0, -10, 100_001] {
        assert_eq!(
            RuntimeMinutes::parse_i64(invalid).unwrap_err(),
            ItemMetadataError::RuntimeInvalid
        );
    }
    for invalid in ["", "0", "-5", "100001", "90.5", "two"] {
        assert_eq!(
            RuntimeMinutes::parse_str(invalid).unwrap_err(),
            ItemMetadataError::RuntimeInvalid,
            "{invalid:?}"
        );
    }
}

#[test]
fn vote_average_validates_range_and_formats_cleanly() {
    assert_eq!(VoteAverage::parse_f64(0.0).unwrap().into_inner(), 0.0);
    assert_eq!(VoteAverage::parse_f64(-0.0).unwrap().into_inner(), 0.0);
    assert_eq!(VoteAverage::parse_f64(10.0).unwrap().into_inner(), 10.0);
    assert_eq!(
        VoteAverage::parse_str("  7.65  ").unwrap().into_inner(),
        7.65
    );
    for invalid in [-0.1, 10.1, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            VoteAverage::parse_f64(invalid).unwrap_err(),
            ItemMetadataError::VoteAverageInvalid
        );
    }
    for invalid in ["", "NaN", "inf", "-1", "10.5", "great"] {
        assert_eq!(
            VoteAverage::parse_str(invalid).unwrap_err(),
            ItemMetadataError::VoteAverageInvalid,
            "{invalid:?}"
        );
    }
    assert_eq!(format_vote_average(None), "");
    assert_eq!(format_vote_average(Some(0.0)), "");
    assert_eq!(format_vote_average(Some(-2.0)), "");
    assert_eq!(format_vote_average(Some(f64::NAN)), "");
    assert_eq!(format_vote_average(Some(8.0)), "8");
    assert_eq!(format_vote_average(Some(8.7)), "8.7");
    assert_eq!(format_vote_average(Some(7.65)), "7.65");
}

#[test]
fn poster_path_accepts_https_urls() {
    let https = PosterPath::parse("https://images.example.com/posters/movie.jpg").unwrap();
    assert_eq!(
        https.preview_url(),
        "https://images.example.com/posters/movie.jpg"
    );
    assert!(PosterPath::parse("https://images.example.com:8443/p.jpg?w=500#top").is_ok());
    assert!(PosterPath::parse("https://[::1]/poster.jpg").is_ok());
}

#[test]
fn poster_path_accepts_provider_paths() {
    let provider = PosterPath::parse("/provider/movie-poster.jpg").unwrap();
    assert_eq!(
        provider.preview_url(),
        "https://image.tmdb.org/t/p/w500/provider/movie-poster.jpg"
    );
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
    let error = WatchlistItemChanges::new(1, 2, ItemFieldUpdates::default()).unwrap_err();
    assert_eq!(error, ItemMetadataError::NoFieldsToUpdate);
    assert_eq!(error.message(), "No fields to update.");
}

#[test]
fn watchlist_item_changes_accepts_single_metadata_field_clear() {
    let changes = WatchlistItemChanges::new(
        1,
        2,
        ItemFieldUpdates {
            vote_average: FieldPatch::Clear,
            ..ItemFieldUpdates::default()
        },
    )
    .unwrap();
    assert_eq!(changes.watchlist_id(), 1);
    assert_eq!(changes.item_id(), 2);
}
