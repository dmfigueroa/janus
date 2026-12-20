use chrono::{DateTime, Datelike, NaiveDate, Utc};

pub(crate) const MAX_WATCHLIST_NAME_CHARS: usize = 120;
pub(crate) const MAX_WATCHLIST_DESCRIPTION_CHARS: usize = 2000;
pub(crate) const MAX_ITEM_TITLE_CHARS: usize = 250;
pub(crate) const MAX_LINEUP_NAME_CHARS: usize = 120;
const MAX_VISIBLE_AUTHORS: usize = 3;

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

pub(crate) fn poster_url(path: &str, image_base: &str) -> String {
    if path.is_empty() {
        String::new()
    } else if path.starts_with("https://") || path.starts_with("http://") {
        path.into()
    } else {
        format!("{image_base}{}", path.trim_start_matches('/'))
    }
}

pub(crate) fn format_count(value: impl std::fmt::Display) -> String {
    let digits = value.to_string();
    let len = digits.len();
    if len <= 3 {
        return digits;
    }
    let mut formatted = String::with_capacity(len + (len - 1) / 3);
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (len - index).is_multiple_of(3) {
            formatted.push(',');
        }
        formatted.push(character);
    }
    formatted
}

pub(crate) fn format_runtime(minutes: Option<i64>) -> String {
    let Some(minutes) = minutes.filter(|&minutes| minutes > 0) else {
        return String::new();
    };
    match (minutes / 60, minutes % 60) {
        (hours, remainder) if hours > 0 && remainder > 0 => {
            format!("{}h {remainder}m", format_count(hours))
        }
        (hours, _) if hours > 0 => format!("{}h", format_count(hours)),
        (_, remainder) => format!("{remainder}m"),
    }
}

pub(crate) fn format_authors(authors: &[String]) -> (String, String) {
    if authors.is_empty() {
        return (String::new(), String::new());
    }
    let full = authors.join(", ");
    if authors.len() <= MAX_VISIBLE_AUTHORS {
        return (full.clone(), full);
    }
    let visible = authors[..MAX_VISIBLE_AUTHORS].join(", ");
    (
        format!("{visible} +{} more", authors.len() - MAX_VISIBLE_AUTHORS),
        full,
    )
}

pub(crate) fn display_year_str(date: &str) -> &str {
    if date.is_empty() {
        "TBA"
    } else {
        date.split_once('-').map_or(date, |(year, _)| year)
    }
}

pub(crate) fn display_year(date: &str) -> String {
    display_year_str(date).into()
}

pub(crate) fn format_release_date(date: &str, include_year: bool) -> String {
    if date.is_empty() {
        return String::new();
    }
    let parts: Vec<&str> = date.split('-').collect();
    let month_name = |year: &str, month: &str| -> Option<&'static str> {
        (year.len() == 4 && month.len() == 2)
            .then(|| {
                month
                    .parse::<usize>()
                    .ok()?
                    .checked_sub(1)
                    .and_then(|i| MONTHS.get(i).copied())
            })
            .flatten()
    };
    match parts.as_slice() {
        [year, month, day] if day.len() == 2 => {
            if let Some(name) = month_name(year, month) {
                let day = day.trim_start_matches('0');
                return if include_year {
                    format!("{name} {day}, {year}")
                } else {
                    format!("{name} {day}")
                };
            }
        }
        [year, month] => {
            if let Some(name) = month_name(year, month) {
                return if include_year {
                    format!("{name} {year}")
                } else {
                    name.into()
                };
            }
        }
        [year] if year.len() == 4 && year.bytes().all(|byte| byte.is_ascii_digit()) => {
            return (*year).into();
        }
        _ => {}
    }
    String::new()
}

pub(crate) fn format_timestamp_date(value: &str) -> Option<String> {
    let trimmed = value.trim();
    let date = DateTime::parse_from_rfc3339(trimmed)
        .map(|parsed| parsed.with_timezone(&Utc).date_naive())
        .ok()
        .or_else(|| {
            let prefix = trimmed.split(['T', ' ']).next().unwrap_or(trimmed);
            NaiveDate::parse_from_str(prefix, "%Y-%m-%d").ok()
        })?;
    if date.year() <= 1970 {
        return None;
    }
    let month_name = MONTHS.get(date.month0() as usize)?;
    Some(format!("{month_name} {}, {}", date.day(), date.year()))
}

pub(crate) fn format_paused_date(value: &str) -> Option<String> {
    format_timestamp_date(value)
}
