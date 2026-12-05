use super::super::{MediaType, WatchlistItem, WatchlistSummary};
use super::BrowseCard;

const TMDB_POSTER_PREFIX: &str = "https://image.tmdb.org/t/p/w500/";

pub(super) struct CardContext<'a> {
    pub(super) surface: &'static str,
    pub(super) target: &'static str,
    pub(super) menu_id: &'a str,
    pub(super) lineup_id: &'a str,
    pub(super) query: &'a str,
    pub(super) cursor: &'a str,
    pub(super) up_next: bool,
}

pub(crate) fn lineup_card(
    summary: &WatchlistSummary,
    surface: &'static str,
    target: &'static str,
    menu_scope: &str,
    lineup_id: Option<i64>,
) -> BrowseCard {
    let menu_id = format!("card-menu-{}-{menu_scope}", summary.watchlist.id);
    let lineup_id = lineup_id.map(|id| id.to_string()).unwrap_or_default();
    card(
        summary,
        CardContext {
            surface,
            target,
            menu_id: &menu_id,
            lineup_id: &lineup_id,
            query: "",
            cursor: "",
            up_next: true,
        },
    )
}

pub(super) fn card(summary: &WatchlistSummary, context: CardContext<'_>) -> BrowseCard {
    let stats = &summary.stats;
    let cover = stats.cover_image.as_deref().unwrap_or_default();
    let next_item = stats.next_unwatched.as_ref();
    let (featured_title, featured_subtitle) = featured(summary);
    BrowseCard {
        id: summary.watchlist.id,
        name: summary.watchlist.name.clone(),
        watched: stats.watched_items,
        total: stats.total_items,
        progress: stats.progress,
        complete: summary.is_completed(),
        show_progress: stats.watched_items > 0,
        cover: poster(cover),
        cover_is_episode: stats.cover_media_type == Some(MediaType::Episode),
        next_label: next_item.map(next_label),
        paused_since: summary.watchlist.paused_at.as_deref().map(paused_date),
        surface: context.surface,
        target: context.target,
        menu_id: context.menu_id.to_owned(),
        lineup_id: context.lineup_id.to_owned(),
        query: context.query.to_owned(),
        cursor: context.cursor.to_owned(),
        next_item_id: next_item.map(|item| item.id),
        next_title: next_item.map(|item| item.title.clone()).unwrap_or_default(),
        can_skip: summary.eligible() && next_item.is_some(),
        can_rotate: next_item.is_some() && !summary.is_paused(),
        paused: summary.is_paused(),
        up_next: context.up_next,
        featured_title,
        featured_subtitle,
    }
}

fn featured(summary: &WatchlistSummary) -> (String, Option<String>) {
    let Some(item) = summary.stats.next_unwatched.as_ref() else {
        return (summary.watchlist.name.clone(), None);
    };
    match item
        .parent_title
        .as_deref()
        .filter(|title| !title.is_empty())
    {
        Some(parent) => (parent.to_owned(), Some(next_label(item))),
        None => (item.title.clone(), None),
    }
}

pub(crate) fn next_item_label(item: &WatchlistItem) -> String {
    next_label(item)
}

pub(crate) fn next_item_with_parent_label(item: &WatchlistItem) -> String {
    let detail = next_label(item);
    let Some(parent_title) = item
        .parent_title
        .as_deref()
        .filter(|title| !title.is_empty())
    else {
        return detail;
    };
    if detail == item.title {
        return parent_title.to_owned();
    }
    match detail
        .split(" • ")
        .next()
        .filter(|marker| !marker.is_empty())
    {
        Some(marker) => format!("{parent_title} • {marker}"),
        None => parent_title.to_owned(),
    }
}

fn next_label(item: &WatchlistItem) -> String {
    let episode = item
        .episode
        .as_deref()
        .filter(|episode| !episode.is_empty());
    let Some(episode) = episode else {
        return item.title.clone();
    };
    if !matches!(item.media_type, MediaType::Episode | MediaType::Anime) {
        return format!("{episode} • {}", item.title);
    }
    let marker = match (item.source.as_str(), item.season) {
        ("custom", _) => episode.to_owned(),
        (_, Some(season)) => format!("S{season}:E{episode}"),
        (_, None) => format!("E{episode}"),
    };
    format!("{marker} • {}", item.title)
}

fn paused_date(value: &str) -> String {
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
    let date = value.split(['T', ' ']).next().unwrap_or(value);
    let mut parts = date.split('-');
    let (Some(year), Some(month), Some(day)) = (parts.next(), parts.next(), parts.next()) else {
        return value.to_owned();
    };
    let (Ok(month), Ok(day)) = (month.parse::<usize>(), day.parse::<u32>()) else {
        return value.to_owned();
    };
    let Some(name) = month.checked_sub(1).and_then(|month| MONTHS.get(month)) else {
        return value.to_owned();
    };
    format!("{name} {day}, {year}")
}

fn poster(path: &str) -> String {
    super::super::poster::poster_url(path, TMDB_POSTER_PREFIX)
}
