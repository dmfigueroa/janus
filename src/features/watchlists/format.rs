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
    let hours = minutes / 60;
    let remainder = minutes % 60;
    if hours > 0 && remainder > 0 {
        format!("{}h {remainder}m", format_count(hours))
    } else if hours > 0 {
        format!("{}h", format_count(hours))
    } else {
        format!("{remainder}m")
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
    let remaining = authors.len() - MAX_VISIBLE_AUTHORS;
    (format!("{visible} +{remaining} more"), full)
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
    if let Some((year, month, day)) = parse_ymd(date) {
        let month_name = MONTHS[month as usize - 1];
        let day = day.trim_start_matches('0');
        return if include_year {
            format!("{month_name} {day}, {year}")
        } else {
            format!("{month_name} {day}")
        };
    }
    if let Some((year, month)) = parse_ym(date) {
        let month_name = MONTHS[month as usize - 1];
        return if include_year {
            format!("{month_name} {year}")
        } else {
            month_name.into()
        };
    }
    if date.chars().count() == 4 && date.chars().all(|character| character.is_ascii_digit()) {
        return date.into();
    }
    String::new()
}

fn parse_month(year: &str, month: &str) -> Option<u8> {
    if year.len() != 4 || month.len() != 2 {
        return None;
    }
    month.parse::<u8>().ok().filter(|m| (1..=12).contains(m))
}

fn parse_ymd(date: &str) -> Option<(&str, u8, &str)> {
    let (year, rest) = date.split_once('-')?;
    let (month, day) = rest.split_once('-')?;
    (day.len() == 2).then(|| parse_month(year, month).map(|m| (year, m, day)))?
}

fn parse_ym(date: &str) -> Option<(&str, u8)> {
    let (year, month) = date.split_once('-')?;
    (!month.contains('-')).then(|| parse_month(year, month).map(|m| (year, m)))?
}

pub(crate) fn format_timestamp_date(value: &str) -> Option<String> {
    let trimmed = value.trim();
    let date = if let Ok(parsed) = DateTime::parse_from_rfc3339(trimmed) {
        parsed.with_timezone(&Utc).date_naive()
    } else {
        let prefix = trimmed.split(['T', ' ']).next().unwrap_or(trimmed);
        NaiveDate::parse_from_str(prefix, "%Y-%m-%d").ok()?
    };
    if date.year() <= 1970 {
        return None;
    }
    let month_name = MONTHS.get(date.month0() as usize)?;
    Some(format!("{month_name} {}, {}", date.day(), date.year()))
}

pub(crate) fn format_paused_date(value: &str) -> Option<String> {
    format_timestamp_date(value)
}
