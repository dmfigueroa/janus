use super::format::MAX_ITEM_TITLE_CHARS;
use super::storage::{bump_revision, immediate};
use super::write::UpdateOutcome;
use super::{FieldPatch, Watchlists};
use crate::database::entities::{authors::Authors, watchlist_items};
use chrono::NaiveDate;
use sea_orm::{ColumnTrait, DbErr, EntityTrait, QueryFilter, TransactionTrait, sea_query::Expr};

const MAX_AUTHORS: usize = 50;
const MAX_AUTHOR_CHARS: usize = 120;
const MAX_SEASON: i64 = 9999;
const MAX_EPISODE_CHARS: usize = 50;
const MAX_RUNTIME_MINUTES: i64 = 100_000;

macro_rules! error_enum {
    ($name:ident { $($variant:ident => $message:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($variant),+ }
        impl $name {
            pub fn message(self) -> &'static str { match self { $(Self::$variant => $message),+ } }
        }
        impl std::fmt::Display for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { formatter.write_str(self.message()) }
        }
        impl std::error::Error for $name {}
    };
}

error_enum!(ItemMetadataError {
    TitleRequired => "Title is required.",
    TitleTooLong => "Title must be 250 characters or fewer.",
    ParentTitleBlank => "Parent title cannot be blank.",
    ParentTitleTooLong => "Parent title must be 250 characters or fewer.",
    AuthorsEmpty => "Authors must include at least one author.",
    AuthorBlank => "Author names cannot be blank.",
    AuthorLineBreak => "Author names cannot contain line breaks.",
    TooManyAuthors => "Authors must contain 50 or fewer entries.",
    AuthorTooLong => "Each author name must be 120 characters or fewer.",
    SeasonInvalid => "Season must be a whole number between 0 and 9999.",
    EpisodeBlank => "Episode or issue number cannot be blank.",
    EpisodeTooLong => "Episode or issue number must be 50 characters or fewer.",
    ReleaseDateFormat => "Release date must be YYYY or YYYY-MM-DD.",
    ReleaseDateInvalid => "Release date must be a valid calendar date.",
    RuntimeInvalid => "Runtime must be a whole number of minutes greater than 0.",
    VoteAverageInvalid => "Rating must be a number between 0 and 10.",
    PosterPathScheme => "Poster image must be an HTTPS URL or a provider path beginning with /.",
    PosterPathSpaces => "Poster image path must start with / and contain no spaces.",
    NoFieldsToUpdate => "No fields to update.",
});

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
                ($min..=$max).contains(&value).then_some(Self(value)).ok_or(ItemMetadataError::$err)
            }
            pub fn parse_str(value: &str) -> Result<Self, ItemMetadataError> {
                value.trim().parse::<i64>().map_err(|_| ItemMetadataError::$err).and_then(Self::parse_i64)
            }
            pub fn into_inner(self) -> i64 {
                self.0
            }
        }
    };
}

trimmed_text_newtype!(ItemTitle, MAX_ITEM_TITLE_CHARS, TitleRequired, TitleTooLong);
trimmed_text_newtype!(ParentTitle, MAX_ITEM_TITLE_CHARS, ParentTitleBlank, ParentTitleTooLong);
trimmed_text_newtype!(EpisodeLabel, MAX_EPISODE_CHARS, EpisodeBlank, EpisodeTooLong);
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
        let lines: Vec<String> =
            value.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_owned).collect();
        if lines.is_empty() { Ok(None) } else { Self::parse_list(lines).map(Some) }
    }
    pub fn as_slice(&self) -> &[String] {
        &self.0
    }
    pub fn into_inner(self) -> Authors {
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
            && [&bytes[0..4], &bytes[5..7], &bytes[8..10]].iter().all(|part| part.iter().all(u8::is_ascii_digit))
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
        value.trim().parse::<f64>().map_err(|_| ItemMetadataError::VoteAverageInvalid).and_then(Self::parse_f64)
    }
    pub fn into_inner(self) -> f64 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PosterPath(String);
impl PosterPath {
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
            && !rest.chars().any(|character| character.is_whitespace() || character.is_control())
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
            format!("https://image.tmdb.org/t/p/w500{}", self.0)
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
    formatted.strip_suffix(".0").unwrap_or(&formatted).to_owned()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemFieldUpdates {
    pub title: Option<ItemTitle>,
    pub parent_title: FieldPatch<ParentTitle>,
    pub authors: FieldPatch<ItemAuthors>,
    pub season: FieldPatch<SeasonNumber>,
    pub episode: FieldPatch<EpisodeLabel>,
    pub release_date: FieldPatch<ReleaseDate>,
    pub runtime: FieldPatch<RuntimeMinutes>,
    pub vote_average: FieldPatch<VoteAverage>,
    pub poster_path: FieldPatch<PosterPath>,
}
impl ItemFieldUpdates {
    pub fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.parent_title.is_keep()
            && self.authors.is_keep()
            && self.season.is_keep()
            && self.episode.is_keep()
            && self.release_date.is_keep()
            && self.runtime.is_keep()
            && self.vote_average.is_keep()
            && self.poster_path.is_keep()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WatchlistItemChanges {
    watchlist_id: i64,
    item_id: i64,
    updates: ItemFieldUpdates,
}
impl WatchlistItemChanges {
    pub fn new(watchlist_id: i64, item_id: i64, updates: ItemFieldUpdates) -> Result<Self, ItemMetadataError> {
        if updates.is_empty() {
            return Err(ItemMetadataError::NoFieldsToUpdate);
        }
        Ok(Self { watchlist_id, item_id, updates })
    }
    pub fn watchlist_id(&self) -> i64 {
        self.watchlist_id
    }
    pub fn item_id(&self) -> i64 {
        self.item_id
    }
}

impl Watchlists {
    pub async fn edit_watchlist_item(&self, changes: WatchlistItemChanges) -> Result<UpdateOutcome, DbErr> {
        let watchlist_id = changes.watchlist_id;
        let transaction = self.0.begin_with_options(immediate()).await?;
        let outcome = edit_watchlist_item_in(&transaction, changes).await?;
        if outcome == UpdateOutcome::Updated {
            bump_revision(&transaction, watchlist_id).await?;
            transaction.commit().await?;
        } else {
            transaction.rollback().await?;
        }
        Ok(outcome)
    }
}

pub(crate) async fn edit_watchlist_item_in<C: sea_orm::ConnectionTrait>(
    transaction: &C,
    changes: WatchlistItemChanges,
) -> Result<UpdateOutcome, DbErr> {
    use watchlist_items::Column;
    let updates = changes.updates;
    let mut update = watchlist_items::Entity::update_many()
        .filter(Column::Id.eq(changes.item_id))
        .filter(Column::WatchlistId.eq(changes.watchlist_id));
    if let Some(title) = updates.title {
        update = update.col_expr(Column::Title, Expr::val(title.into_inner()));
    }
    let authors = updates
        .authors
        .try_map(|authors| serde_json::to_string(&authors.0))
        .map_err(|error| DbErr::Custom(error.to_string()))?;
    if let Some(value) = authors.into_sql_value(Some) {
        update = update.col_expr(Column::Authors, Expr::val(value));
    }
    macro_rules! patch {
        ($($col:ident => $field:expr),+ $(,)?) => {
            $(if let Some(value) = $field.into_sql_value(|inner| Some(inner.into_inner())) {
                update = update.col_expr(Column::$col, Expr::val(value));
            })+
        };
    }
    patch!(
        ParentTitle => updates.parent_title, Season => updates.season, Episode => updates.episode,
        ReleaseDate => updates.release_date, Runtime => updates.runtime,
        VoteAverage => updates.vote_average, PosterPath => updates.poster_path,
    );
    Ok(if update.exec(transaction).await?.rows_affected > 0 { UpdateOutcome::Updated } else { UpdateOutcome::NotFound })
}
