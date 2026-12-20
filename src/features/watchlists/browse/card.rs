use super::super::format::{format_count, format_paused_date};
use super::super::{MediaType, WatchlistItem, WatchlistSummary, WatchlistSurface};
use super::BrowseCard;

const TMDB_POSTER_PREFIX: &str = "https://image.tmdb.org/t/p/w500/";

pub(crate) fn mark_priority_covers(cards: &mut [BrowseCard]) {
    for card in cards
        .iter_mut()
        .take(4)
        .filter(|card| !card.cover.is_empty())
        .take(2)
    {
        card.priority_cover = true;
    }
}

impl BrowseCard {
    pub fn watched_label(&self) -> String {
        format_count(self.watched)
    }

    pub fn total_label(&self) -> String {
        format_count(self.total)
    }

    pub fn menu_url(&self) -> String {
        let mut params = form_urlencoded::Serializer::new(String::new());
        params
            .append_pair("surface", self.surface.as_str())
            .append_pair("menuId", &self.menu_id);
        for (key, value) in [
            ("lineupId", self.lineup_id.as_str()),
            ("query", self.query.as_str()),
            ("cursor", self.cursor.as_str()),
        ] {
            if !value.is_empty() {
                params.append_pair(key, value);
            }
        }
        format!("/watchlists/{}/menu?{}", self.id, params.finish())
    }
}

pub(super) struct CardContext<'a> {
    pub(super) surface: WatchlistSurface,
    pub(super) target: &'static str,
    pub(super) menu_id: &'a str,
    pub(super) lineup_id: &'a str,
    pub(super) query: &'a str,
    pub(super) cursor: &'a str,
    pub(super) up_next: bool,
}

pub(crate) fn lineup_card(
    summary: &WatchlistSummary,
    surface: WatchlistSurface,
    menu_scope: &str,
    lineup_id: Option<i64>,
) -> BrowseCard {
    let menu_id = format!("card-menu-{}-{menu_scope}", summary.watchlist.id);
    let lineup_id = lineup_id.map(|id| id.to_string()).unwrap_or_default();
    card(
        summary,
        CardContext {
            surface,
            target: surface.card_target().unwrap_or("#watch-now"),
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
    let next_item = stats.next_unwatched.as_ref();
    let (featured_title, featured_subtitle) = match next_item {
        None => (summary.watchlist.name.clone(), None),
        Some(item) => match item
            .parent_title
            .as_deref()
            .filter(|title| !title.is_empty())
        {
            Some(parent) => (parent.to_owned(), Some(next_item_label(item))),
            None => (item.title.clone(), None),
        },
    };
    BrowseCard {
        id: summary.watchlist.id,
        name: summary.watchlist.name.clone(),
        watched: stats.watched_items,
        total: stats.total_items,
        progress: stats.progress,
        complete: summary.is_completed(),
        show_progress: stats.watched_items > 0,
        cover: super::super::poster_url(
            stats.cover_image.as_deref().unwrap_or_default(),
            TMDB_POSTER_PREFIX,
        ),
        cover_is_episode: stats.cover_media_type == Some(MediaType::Episode),
        priority_cover: false,
        next_label: next_item.map(next_item_label),
        paused_since: summary
            .watchlist
            .paused_at
            .as_deref()
            .and_then(format_paused_date),
        paused_at_iso: summary.watchlist.paused_at.clone(),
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

pub(crate) fn next_item_label(item: &WatchlistItem) -> String {
    let Some(episode) = item
        .episode
        .as_deref()
        .filter(|episode| !episode.is_empty())
    else {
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

pub(crate) fn next_item_with_parent_label(item: &WatchlistItem) -> String {
    let detail = next_item_label(item);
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
