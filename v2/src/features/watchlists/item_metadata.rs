use super::format::MAX_ITEM_TITLE_CHARS;
use super::write::UpdateOutcome;
use super::{FieldPatch, Watchlists};
use crate::database::entities::watchlist_items;
use chrono::NaiveDate;
use sea_orm::{ColumnTrait, DbErr, EntityTrait, QueryFilter, sea_query::Expr};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemMetadataError {
    TitleRequired,
    TitleTooLong,
    ReleaseDateFormat,
    ReleaseDateInvalid,
    PosterPathScheme,
    PosterPathSpaces,
    NoFieldsToUpdate,
}

impl ItemMetadataError {
    pub fn message(self) -> &'static str {
        match self {
            Self::TitleRequired => "Title is required.",
            Self::TitleTooLong => "Title must be 250 characters or fewer.",
            Self::ReleaseDateFormat => "Release date must be YYYY or YYYY-MM-DD.",
            Self::ReleaseDateInvalid => "Release date must be a valid calendar date.",
            Self::PosterPathScheme => {
                "Poster image must be an HTTPS URL or a provider path beginning with /."
            }
            Self::PosterPathSpaces => "Poster image path must start with / and contain no spaces.",
            Self::NoFieldsToUpdate => "No fields to update.",
        }
    }
}

impl std::fmt::Display for ItemMetadataError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.message())
    }
}

impl std::error::Error for ItemMetadataError {}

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PosterPath(String);

impl PosterPath {
    pub fn parse(value: &str) -> Result<Self, ItemMetadataError> {
        if is_image_proxy(value) {
            return Err(ItemMetadataError::PosterPathScheme);
        }
        if value.starts_with('/') {
            if value.len() > 1 && !value.chars().any(char::is_whitespace) {
                return Ok(Self(value.to_owned()));
            }
            return Err(ItemMetadataError::PosterPathSpaces);
        }
        if is_valid_https_url(value) {
            return Ok(Self(value.to_owned()));
        }
        Err(ItemMetadataError::PosterPathScheme)
    }

    pub fn preview_url(&self) -> String {
        crate::images::display_url(&self.0, crate::images::ThumbSize::W500)
    }

    pub fn into_inner(self) -> String {
        self.0
    }
}

fn is_image_proxy(value: &str) -> bool {
    request_path(value) == "/img"
}

fn request_path(value: &str) -> &str {
    let path = if let Some(rest) = value.strip_prefix("https://") {
        match rest.find('/') {
            Some(index) => &rest[index..],
            None => "",
        }
    } else {
        value
    };
    path.split(['?', '#']).next().unwrap_or(path)
}

fn is_valid_https_url(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("https://") else {
        return false;
    };
    if rest.is_empty()
        || rest
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
    {
        return false;
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return false;
    }
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host_port)| host_port);
    if host_port.is_empty() {
        return false;
    }
    if let Some(ipv6_rest) = host_port.strip_prefix('[') {
        let Some((inside, after_bracket)) = ipv6_rest.split_once(']') else {
            return false;
        };
        if inside.is_empty()
            || !inside
                .chars()
                .all(|character| character.is_ascii_hexdigit() || matches!(character, ':' | '.'))
        {
            return false;
        }
        return after_bracket.is_empty()
            || after_bracket
                .strip_prefix(':')
                .is_some_and(is_valid_optional_port);
    }
    let (host, port) = match host_port.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (host_port, None),
    };
    if host.is_empty()
        || host.chars().any(|character| {
            matches!(
                character,
                '#' | '/' | ':' | '<' | '>' | '?' | '@' | '[' | '\\' | ']' | '^' | '|'
            )
        })
    {
        return false;
    }
    port.is_none_or(is_valid_optional_port)
}

fn is_valid_optional_port(port: &str) -> bool {
    port.is_empty()
        || (port.bytes().all(|byte| byte.is_ascii_digit()) && port.parse::<u16>().is_ok())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchlistItemChanges {
    watchlist_id: i64,
    item_id: i64,
    title: Option<ItemTitle>,
    release_date: FieldPatch<ReleaseDate>,
    poster_path: FieldPatch<PosterPath>,
}

impl WatchlistItemChanges {
    pub fn new(
        watchlist_id: i64,
        item_id: i64,
        title: Option<ItemTitle>,
        release_date: FieldPatch<ReleaseDate>,
        poster_path: FieldPatch<PosterPath>,
    ) -> Result<Self, ItemMetadataError> {
        if title.is_none() && release_date.is_keep() && poster_path.is_keep() {
            return Err(ItemMetadataError::NoFieldsToUpdate);
        }
        Ok(Self {
            watchlist_id,
            item_id,
            title,
            release_date,
            poster_path,
        })
    }

    pub fn watchlist_id(&self) -> i64 {
        self.watchlist_id
    }

    pub fn item_id(&self) -> i64 {
        self.item_id
    }
}

impl Watchlists {
    pub async fn edit_watchlist_item(
        &self,
        changes: WatchlistItemChanges,
    ) -> Result<UpdateOutcome, DbErr> {
        let mut update = watchlist_items::Entity::update_many()
            .filter(watchlist_items::Column::Id.eq(changes.item_id))
            .filter(watchlist_items::Column::WatchlistId.eq(changes.watchlist_id));
        if let Some(title) = changes.title {
            update = update.col_expr(
                watchlist_items::Column::Title,
                Expr::val(title.into_inner()),
            );
        }
        if let Some(value) = changes
            .release_date
            .into_sql_value(|date| Some(date.into_inner()))
        {
            update = update.col_expr(watchlist_items::Column::ReleaseDate, Expr::val(value));
        }
        if let Some(value) = changes
            .poster_path
            .into_sql_value(|path| Some(path.into_inner()))
        {
            update = update.col_expr(watchlist_items::Column::PosterPath, Expr::val(value));
        }
        let updated = update.exec(&self.0).await?;
        Ok(if updated.rows_affected > 0 {
            UpdateOutcome::Updated
        } else {
            UpdateOutcome::NotFound
        })
    }
}
