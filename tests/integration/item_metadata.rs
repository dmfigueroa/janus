use janus_v2::{
    EpisodeLabel, ItemAuthors, ItemMetadataError, ItemTitle, ParentTitle, PosterPath, ReleaseDate, RuntimeMinutes,
    SeasonNumber, VoteAverage, format_vote_average,
};

#[test]
fn text_and_author_metadata_parsers() {
    assert_eq!(ItemTitle::parse("  Movie  ").unwrap().into_inner(), "Movie");
    for blank in ["", "   "] {
        assert_eq!(ItemTitle::parse(blank).unwrap_err(), ItemMetadataError::TitleRequired);
        assert_eq!(ParentTitle::parse(blank).unwrap_err(), ItemMetadataError::ParentTitleBlank);
        assert_eq!(EpisodeLabel::parse(blank).unwrap_err(), ItemMetadataError::EpisodeBlank);
    }
    assert_eq!(ParentTitle::parse(&"a".repeat(251)).unwrap_err(), ItemMetadataError::ParentTitleTooLong);
    assert_eq!(EpisodeLabel::parse(&"1".repeat(51)).unwrap_err(), ItemMetadataError::EpisodeTooLong);

    assert_eq!(
        ItemAuthors::parse_list(vec!["  Frank Herbert ".into(), "Neil Gaiman".into()]).unwrap().as_slice(),
        &["Frank Herbert", "Neil Gaiman"]
    );
    assert_eq!(ItemAuthors::parse_list(vec![]).unwrap_err(), ItemMetadataError::AuthorsEmpty);
    assert_eq!(
        ItemAuthors::parse_list(vec!["Valid".into(), "   ".into()]).unwrap_err(),
        ItemMetadataError::AuthorBlank
    );
    assert_eq!(ItemAuthors::parse_list(vec!["Asimov\nIsaac".into()]).unwrap_err(), ItemMetadataError::AuthorLineBreak);
    assert_eq!(ItemAuthors::parse_list(vec!["Author".into(); 51]).unwrap_err(), ItemMetadataError::TooManyAuthors);
    assert_eq!(ItemAuthors::parse_list(vec!["x".repeat(121)]).unwrap_err(), ItemMetadataError::AuthorTooLong);
    assert_eq!(ItemAuthors::parse_lines(" \n\r\n  ").unwrap(), None);
    assert_eq!(
        ItemAuthors::parse_lines(" Asimov, Isaac \r\n\n Martin Luther King, Jr. \n").unwrap().unwrap().as_slice(),
        &["Asimov, Isaac", "Martin Luther King, Jr."]
    );
}

#[test]
fn numeric_and_calendar_date_parsers() {
    for valid in [0, 1, 9999] {
        assert_eq!(SeasonNumber::parse_i64(valid).unwrap().into_inner(), valid);
    }
    for invalid in [-1, 10_000] {
        assert_eq!(SeasonNumber::parse_i64(invalid).unwrap_err(), ItemMetadataError::SeasonInvalid);
    }
    for invalid in ["", "10000", "1.5", "abc"] {
        assert_eq!(SeasonNumber::parse_str(invalid).unwrap_err(), ItemMetadataError::SeasonInvalid, "{invalid:?}");
    }

    for valid in ["2025", "1999", "2024-02-29", "2000-02-29", "2025-02-03"] {
        assert_eq!(ReleaseDate::parse(valid).unwrap().into_inner(), valid);
    }
    for malformed in ["", "25", "2025-2-3", "2025/02/03", " 2025 "] {
        assert_eq!(ReleaseDate::parse(malformed).unwrap_err(), ItemMetadataError::ReleaseDateFormat, "{malformed}");
    }
    for impossible in ["2025-02-29", "1900-02-29", "2025-04-31", "2025-00-10", "2025-13-01", "2025-01-00"] {
        assert_eq!(ReleaseDate::parse(impossible).unwrap_err(), ItemMetadataError::ReleaseDateInvalid, "{impossible}");
    }

    for valid in [1, 45, 100_000] {
        assert_eq!(RuntimeMinutes::parse_i64(valid).unwrap().into_inner(), valid);
    }
    for invalid in [0, -10, 100_001] {
        assert_eq!(RuntimeMinutes::parse_i64(invalid).unwrap_err(), ItemMetadataError::RuntimeInvalid);
    }

    assert_eq!(VoteAverage::parse_f64(-0.0).unwrap().into_inner(), 0.0);
    assert_eq!(VoteAverage::parse_str("  7.65  ").unwrap().into_inner(), 7.65);
    for invalid in [-0.1, 10.1, f64::NAN, f64::INFINITY] {
        assert_eq!(VoteAverage::parse_f64(invalid).unwrap_err(), ItemMetadataError::VoteAverageInvalid);
    }
    assert_eq!(format_vote_average(Some(0.0)), "");
    assert_eq!(format_vote_average(Some(8.0)), "8");
    assert_eq!(format_vote_average(Some(7.65)), "7.65");
}

#[test]
fn poster_path_security_and_provider_urls() {
    let https = PosterPath::parse("https://images.example.com/posters/movie.jpg").unwrap();
    assert_eq!(https.preview_url(), "https://images.example.com/posters/movie.jpg");
    assert!(PosterPath::parse("https://images.example.com:8443/p.jpg?w=500#top").is_ok());
    assert!(PosterPath::parse("https://[::1]/poster.jpg").is_ok());

    let provider = PosterPath::parse("/provider/movie-poster.jpg").unwrap();
    assert_eq!(provider.preview_url(), "https://image.tmdb.org/t/p/w500/provider/movie-poster.jpg");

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
        assert_eq!(PosterPath::parse(bad_scheme).unwrap_err(), ItemMetadataError::PosterPathScheme, "{bad_scheme}");
    }
    for bad_path in ["/", "/has space.jpg", "/tab\tpath.jpg"] {
        assert_eq!(PosterPath::parse(bad_path).unwrap_err(), ItemMetadataError::PosterPathSpaces, "{bad_path}");
    }
}
