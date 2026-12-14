use super::ItemMetadataError;
use crate::database::entities::authors::Authors;
use crate::features::watchlists::format::MAX_ITEM_TITLE_CHARS;
use chrono::NaiveDate;

const MAX_AUTHORS: usize = 50;
const MAX_AUTHOR_CHARS: usize = 120;
const MAX_SEASON: i64 = 9999;
const MAX_EPISODE_CHARS: usize = 50;
const MAX_RUNTIME_MINUTES: i64 = 100_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemTitle(String);

impl ItemTitle {
    pub fn parse(value: &str) -> Result<Self, ItemMetadataError> {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return Err(ItemMetadataError::TitleRequired);
        }
        if trimmed.chars().count() > MAX_ITEM_TITLE_CHARS {
            return Err(ItemMetadataError::TitleTooLong);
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParentTitle(String);

impl ParentTitle {
    pub fn parse(value: &str) -> Result<Self, ItemMetadataError> {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return Err(ItemMetadataError::ParentTitleBlank);
        }
        if trimmed.chars().count() > MAX_ITEM_TITLE_CHARS {
            return Err(ItemMetadataError::ParentTitleTooLong);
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
            return Ok(None);
        }
        Self::parse_list(lines).map(Some)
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeasonNumber(i64);

impl SeasonNumber {
    pub fn parse_i64(value: i64) -> Result<Self, ItemMetadataError> {
        if (0..=MAX_SEASON).contains(&value) {
            Ok(Self(value))
        } else {
            Err(ItemMetadataError::SeasonInvalid)
        }
    }

    pub fn parse_str(value: &str) -> Result<Self, ItemMetadataError> {
        value
            .trim()
            .parse::<i64>()
            .map_err(|_| ItemMetadataError::SeasonInvalid)
            .and_then(Self::parse_i64)
    }

    pub fn into_inner(self) -> i64 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EpisodeLabel(String);

impl EpisodeLabel {
    pub fn parse(value: &str) -> Result<Self, ItemMetadataError> {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return Err(ItemMetadataError::EpisodeBlank);
        }
        if trimmed.chars().count() > MAX_EPISODE_CHARS {
            return Err(ItemMetadataError::EpisodeTooLong);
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
            let year = value[0..4]
                .parse::<i32>()
                .map_err(|_| ItemMetadataError::ReleaseDateFormat)?;
            let month = value[5..7]
                .parse::<u32>()
                .map_err(|_| ItemMetadataError::ReleaseDateFormat)?;
            let day = value[8..10]
                .parse::<u32>()
                .map_err(|_| ItemMetadataError::ReleaseDateFormat)?;
            if NaiveDate::from_ymd_opt(year, month, day).is_some() {
                return Ok(Self(value.to_owned()));
            }
            return Err(ItemMetadataError::ReleaseDateInvalid);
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeMinutes(i64);

impl RuntimeMinutes {
    pub fn parse_i64(value: i64) -> Result<Self, ItemMetadataError> {
        if (1..=MAX_RUNTIME_MINUTES).contains(&value) {
            Ok(Self(value))
        } else {
            Err(ItemMetadataError::RuntimeInvalid)
        }
    }

    pub fn parse_str(value: &str) -> Result<Self, ItemMetadataError> {
        value
            .trim()
            .parse::<i64>()
            .map_err(|_| ItemMetadataError::RuntimeInvalid)
            .and_then(Self::parse_i64)
    }

    pub fn into_inner(self) -> i64 {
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

pub fn format_vote_average(value: Option<f64>) -> String {
    let Some(rating) = value.filter(|rating| rating.is_finite() && *rating > 0.0) else {
        return String::new();
    };
    let formatted = rating.to_string();
    match formatted.strip_suffix(".0") {
        Some(trimmed) => trimmed.to_owned(),
        None => formatted,
    }
}
