use super::Watchlists;
use super::write::UpdateOutcome;
use sea_orm::{ConnectionTrait, DbErr};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldPatch<T> {
    Keep,
    Clear,
    Replace(T),
}

impl<T> FieldPatch<T> {
    pub fn is_keep(&self) -> bool {
        matches!(self, Self::Keep)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemMetadataError {
    TitleRequired,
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
            let year = parse_decimal(&value[0..4])?;
            let month = parse_decimal(&value[5..7])?;
            let day = parse_decimal(&value[8..10])?;
            if is_valid_civil_date(year, month, day) {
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

fn parse_decimal(slice: &str) -> Result<u32, ItemMetadataError> {
    slice
        .parse::<u32>()
        .map_err(|_| ItemMetadataError::ReleaseDateFormat)
}

fn is_valid_civil_date(year: u32, month: u32, day: u32) -> bool {
    if !(1..=12).contains(&month) || day == 0 {
        return false;
    }
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => return false,
    };
    day <= max_day
}

fn is_leap_year(year: u32) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PosterPath(String);

impl PosterPath {
    const PREVIEW_TMDB_PREFIX: &'static str = "https://image.tmdb.org/t/p/w500";

    pub fn parse(value: &str) -> Result<Self, ItemMetadataError> {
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
        let mut assignments = Vec::with_capacity(3);
        let mut values = Vec::with_capacity(5);
        if let Some(title) = changes.title {
            assignments.push("title=?");
            values.push(title.into_inner().into());
        }
        match changes.release_date {
            FieldPatch::Keep => {}
            FieldPatch::Clear => {
                assignments.push("release_date=?");
                values.push(Option::<String>::None.into());
            }
            FieldPatch::Replace(release_date) => {
                assignments.push("release_date=?");
                values.push(Some(release_date.into_inner()).into());
            }
        }
        match changes.poster_path {
            FieldPatch::Keep => {}
            FieldPatch::Clear => {
                assignments.push("poster_path=?");
                values.push(Option::<String>::None.into());
            }
            FieldPatch::Replace(poster_path) => {
                assignments.push("poster_path=?");
                values.push(Some(poster_path.into_inner()).into());
            }
        }
        values.push(changes.item_id.into());
        values.push(changes.watchlist_id.into());

        let sql = format!(
            "UPDATE watchlist_items SET {} WHERE id=? AND watchlist_id=? RETURNING id",
            assignments.join(", ")
        );
        let updated = self
            .0
            .query_one_raw(super::storage::statement(&sql, values))
            .await?;
        Ok(if updated.is_some() {
            UpdateOutcome::Updated
        } else {
            UpdateOutcome::NotFound
        })
    }
}
