use super::ItemMetadataError;
use crate::database::entities::authors::Authors;
use crate::features::watchlists::format::MAX_ITEM_TITLE_CHARS;
use chrono::NaiveDate;

const MAX_AUTHORS: usize = 50;
const MAX_AUTHOR_CHARS: usize = 120;
const MAX_SEASON: i64 = 9999;
const MAX_EPISODE_CHARS: usize = 50;
const MAX_RUNTIME_MINUTES: i64 = 100_000;

macro_rules! trimmed_text_newtype {
    ($name:ident, $max:expr, $empty:ident, $too_long:ident) => {
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct $name(String);

        impl $name {
            pub fn parse(value: &str) -> Result<Self, ItemMetadataError> {
                let trimmed = value.trim();
                if trimmed.is_empty() {
                    return Err(ItemMetadataError::$empty);
                }
                if trimmed.chars().count() > $max {
                    return Err(ItemMetadataError::$too_long);
                }
                Ok(Self(trimmed.to_owned()))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }

            pub fn into_inner(self) -> String {
                self.0
            }
        }
    };
}

macro_rules! bounded_int_newtype {
    ($name:ident, $min:expr, $max:expr, $err:ident) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name(i64);

        impl $name {
            pub fn parse_i64(value: i64) -> Result<Self, ItemMetadataError> {
                ($min..=$max)
                    .contains(&value)
                    .then_some(Self(value))
                    .ok_or(ItemMetadataError::$err)
            }

            pub fn parse_str(value: &str) -> Result<Self, ItemMetadataError> {
                value
                    .trim()
                    .parse::<i64>()
                    .map_err(|_| ItemMetadataError::$err)
                    .and_then(Self::parse_i64)
            }

            pub fn into_inner(self) -> i64 {
                self.0
            }
        }
    };
}

trimmed_text_newtype!(ItemTitle, MAX_ITEM_TITLE_CHARS, TitleRequired, TitleTooLong);
trimmed_text_newtype!(
    ParentTitle,
    MAX_ITEM_TITLE_CHARS,
    ParentTitleBlank,
    ParentTitleTooLong
);
trimmed_text_newtype!(
    EpisodeLabel,
    MAX_EPISODE_CHARS,
    EpisodeBlank,
    EpisodeTooLong
);
bounded_int_newtype!(SeasonNumber, 0, MAX_SEASON, SeasonInvalid);
bounded_int_newtype!(RuntimeMinutes, 1, MAX_RUNTIME_MINUTES, RuntimeInvalid);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemAuthors(Authors);

impl ItemAuthors {
    pub fn parse_list(values: Vec<String>) -> Result<Self, ItemMetadataError> {
        if values.is_empty() {
            return Err(ItemMetadataError::AuthorsEmpty);
        }
        if values.len() > MAX_AUTHORS {
            return Err(ItemMetadataError::TooManyAuthors);
        }
        let mut cleaned = Vec::with_capacity(values.len());
        for value in values {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Err(ItemMetadataError::AuthorBlank);
            }
            if trimmed.contains(['\n', '\r']) {
                return Err(ItemMetadataError::AuthorLineBreak);
            }
            if trimmed.chars().count() > MAX_AUTHOR_CHARS {
                return Err(ItemMetadataError::AuthorTooLong);
            }
            cleaned.push(trimmed.to_owned());
        }
        Ok(Self(Authors(cleaned)))
    }

    pub fn parse_lines(value: &str) -> Result<Option<Self>, ItemMetadataError> {
        let lines: Vec<String> = value
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect();
        if lines.is_empty() {
            Ok(None)
        } else {
            Self::parse_list(lines).map(Some)
        }
    }

    pub fn as_slice(&self) -> &[String] {
        &self.0
    }

    pub fn into_inner(self) -> Authors {
        self.0
    }

    pub(super) fn to_json_string(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseDate(String);

impl ReleaseDate {
    pub fn parse(value: &str) -> Result<Self, ItemMetadataError> {
        let bytes = value.as_bytes();
        if bytes.len() == 4 && bytes.iter().all(u8::is_ascii_digit) {
            return Ok(Self(value.to_owned()));
        }
        if bytes.len() == 10
            && bytes[4] == b'-'
            && bytes[7] == b'-'
            && bytes[0..4].iter().all(u8::is_ascii_digit)
            && bytes[5..7].iter().all(u8::is_ascii_digit)
            && bytes[8..10].iter().all(u8::is_ascii_digit)
        {
            return NaiveDate::parse_from_str(value, "%Y-%m-%d")
                .map(|_| Self(value.to_owned()))
                .map_err(|_| ItemMetadataError::ReleaseDateInvalid);
        }
        Err(ItemMetadataError::ReleaseDateFormat)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_inner(self) -> String {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoteAverage(f64);

impl VoteAverage {
    pub fn parse_f64(value: f64) -> Result<Self, ItemMetadataError> {
        if value.is_finite() && (0.0..=10.0).contains(&value) {
            Ok(Self(if value == 0.0 { 0.0 } else { value }))
        } else {
            Err(ItemMetadataError::VoteAverageInvalid)
        }
    }

    pub fn parse_str(value: &str) -> Result<Self, ItemMetadataError> {
        value
            .trim()
            .parse::<f64>()
            .map_err(|_| ItemMetadataError::VoteAverageInvalid)
            .and_then(Self::parse_f64)
    }

    pub fn into_inner(self) -> f64 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PosterPath(String);

impl PosterPath {
    const PREVIEW_TMDB_PREFIX: &'static str = "https://image.tmdb.org/t/p/w500";

    pub fn parse(value: &str) -> Result<Self, ItemMetadataError> {
        if value.starts_with('/') {
            return if value.len() > 1 && !value.chars().any(char::is_whitespace) {
                Ok(Self(value.to_owned()))
            } else {
                Err(ItemMetadataError::PosterPathSpaces)
            };
        }
        if let Some(rest) = value.strip_prefix("https://")
            && !rest.starts_with('/')
            && !rest
                .chars()
                .any(|character| character.is_whitespace() || character.is_control())
            && reqwest::Url::parse(value).is_ok_and(|url| url.has_host())
        {
            return Ok(Self(value.to_owned()));
        }
        Err(ItemMetadataError::PosterPathScheme)
    }

    pub fn preview_url(&self) -> String {
        if self.0.starts_with("https://") {
            self.0.clone()
        } else {
            format!("{}{}", Self::PREVIEW_TMDB_PREFIX, self.0)
        }
    }

    pub fn into_inner(self) -> String {
        self.0
    }
}

pub fn format_vote_average(value: Option<f64>) -> String {
    let Some(rating) = value.filter(|rating| rating.is_finite() && *rating > 0.0) else {
        return String::new();
    };
    let formatted = rating.to_string();
    formatted
        .strip_suffix(".0")
        .unwrap_or(&formatted)
        .to_owned()
}
