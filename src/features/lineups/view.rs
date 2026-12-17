use super::{CustomLineup, LineupPreview, LineupReference};
use crate::features::watchlists::browse::{
    BrowseCard, lineup_card, mark_priority_covers, next_item_with_parent_label,
};
use crate::features::watchlists::format::format_count;

const FEATURED_LIMIT: usize = 3;
pub(super) const UPCOMING_LIMIT: usize = 6;

#[derive(Debug)]
pub struct UpcomingChip {
    pub watchlist_id: i64,
    pub label: String,
}

#[derive(Debug)]
pub struct WatchNowLineupView {
    pub key: String,
    pub name: String,
    pub custom_href: Option<String>,
    pub is_custom: bool,
    pub eligible_count: usize,
    pub featured: Vec<BrowseCard>,
    pub upcoming: Vec<UpcomingChip>,
    pub show_view_all: bool,
}

impl WatchNowLineupView {
    pub fn eligible_label(&self) -> String {
        format_count(self.eligible_count)
    }
}

#[derive(Debug)]
pub struct WatchNowView {
    pub lineups: Vec<WatchNowLineupView>,
    selected: Option<usize>,
}

impl WatchNowView {
    pub fn from_lineups_for(lineups: &[LineupPreview], selected_key: Option<&str>) -> Self {
        let mut visible = lineups
            .iter()
            .filter(|lineup| lineup.is_visible_on_watch_now())
            .map(watch_now_lineup)
            .collect::<Vec<_>>();
        let selected = match visible.len() {
            1 => Some(0),
            _ => selected_key
                .and_then(|key| visible.iter().position(|lineup| lineup.key == key.trim())),
        };
        if let Some(index) = selected {
            mark_priority_covers(&mut visible[index].featured);
        }
        Self {
            lineups: visible,
            selected,
        }
    }

    pub fn active_lineup_view(&self) -> Option<&WatchNowLineupView> {
        self.selected.map(|index| &self.lineups[index])
    }
}

#[derive(Debug)]
pub struct CustomLineupView {
    pub id: i64,
    pub name: String,
    pub cards: Vec<BrowseCard>,
    pub empty: bool,
}

impl CustomLineupView {
    pub fn from_lineup(lineup: &CustomLineup) -> Self {
        let scope = format!("lineup-{}", lineup.identity.id);
        let mut cards = lineup
            .eligible_watchlists
            .iter()
            .map(|summary| {
                lineup_card(
                    summary,
                    "lineup",
                    "#lineup-detail",
                    &scope,
                    Some(lineup.identity.id),
                )
            })
            .collect::<Vec<_>>();
        mark_priority_covers(&mut cards);
        let empty = cards.is_empty();
        Self {
            id: lineup.identity.id,
            name: lineup.identity.name.clone(),
            cards,
            empty,
        }
    }
}

fn watch_now_lineup(lineup: &LineupPreview) -> WatchNowLineupView {
    let (key, custom_href, menu_scope) = match lineup.reference {
        LineupReference::System(system_key) => (
            format!("system-{}", system_key.as_str()),
            None,
            format!("watch-now-system-{}", system_key.as_str()),
        ),
        LineupReference::Custom(id) => (
            format!("custom-{id}"),
            Some(format!("/rotations/custom/{id}")),
            format!("watch-now-custom-{id}"),
        ),
    };
    let eligible = &lineup.next_up;
    let eligible_count = lineup.eligible_count;
    let featured = eligible
        .iter()
        .take(FEATURED_LIMIT)
        .map(|summary| lineup_card(summary, "watch-now", "#watch-now", &menu_scope, None))
        .collect();
    let upcoming = eligible
        .iter()
        .skip(FEATURED_LIMIT)
        .take(UPCOMING_LIMIT - FEATURED_LIMIT)
        .filter_map(|summary| {
            let next_item = summary.stats.next_unwatched.as_ref()?;
            Some(UpcomingChip {
                watchlist_id: summary.watchlist.id,
                label: next_item_with_parent_label(next_item),
            })
        })
        .collect();
    let is_custom = custom_href.is_some();
    let show_view_all = is_custom && eligible_count > UPCOMING_LIMIT;
    WatchNowLineupView {
        key,
        name: lineup.identity.name.clone(),
        custom_href,
        is_custom,
        eligible_count,
        featured,
        upcoming,
        show_view_all,
    }
}
