use super::{CustomLineup, Lineup};
use crate::features::watchlists::browse::{
    BrowseCard, lineup_card, mark_priority_covers, next_item_with_parent_label,
};
use crate::features::watchlists::format::format_count;

const FEATURED_LIMIT: usize = 3;
const UPCOMING_LIMIT: usize = 6;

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
    pub active_lineup: String,
    pub has_selected_lineup: bool,
    pub empty: bool,
}

impl WatchNowView {
    pub fn from_lineups(lineups: &[Lineup]) -> Self {
        Self::from_lineups_for(lineups, None)
    }

    pub fn from_lineups_for(lineups: &[Lineup], selected_key: Option<&str>) -> Self {
        let mut visible = lineups
            .iter()
            .filter(|lineup| lineup.is_visible_on_watch_now())
            .map(watch_now_lineup)
            .collect::<Vec<_>>();
        let (active_lineup, has_selected_lineup) = resolve_active_lineup(&visible, selected_key);
        if let Some(active) = visible
            .iter_mut()
            .find(|lineup| lineup.key == active_lineup)
        {
            mark_priority_covers(&mut active.featured);
        }
        let empty = visible.is_empty();
        Self {
            lineups: visible,
            active_lineup,
            has_selected_lineup,
            empty,
        }
    }

    pub fn is_active_lineup(&self, key: &str) -> bool {
        self.active_lineup == key
    }

    pub fn active_lineup_view(&self) -> Option<&WatchNowLineupView> {
        self.lineups
            .iter()
            .find(|lineup| lineup.key == self.active_lineup)
    }

    pub fn start_in_stage(&self) -> bool {
        self.has_selected_lineup || self.lineups.len() <= 1
    }

    pub fn show_back_button(&self) -> bool {
        self.lineups.len() > 1
    }
}

fn resolve_active_lineup(
    visible: &[WatchNowLineupView],
    selected_key: Option<&str>,
) -> (String, bool) {
    if let Some(target) = selected_key.map(str::trim).filter(|key| !key.is_empty())
        && visible.iter().any(|lineup| lineup.key == target)
    {
        return (target.to_owned(), true);
    }
    let fallback = visible
        .first()
        .map(|lineup| lineup.key.clone())
        .unwrap_or_default();
    (fallback, false)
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

fn watch_now_lineup(lineup: &Lineup) -> WatchNowLineupView {
    let (key, custom_href, menu_scope) = match lineup {
        Lineup::System(system) => (
            format!("system-{}", system.system_key.as_str()),
            None,
            format!("watch-now-system-{}", system.system_key.as_str()),
        ),
        Lineup::Custom(custom) => (
            format!("custom-{}", custom.identity.id),
            Some(format!("/rotations/custom/{}", custom.identity.id)),
            format!("watch-now-custom-{}", custom.identity.id),
        ),
    };
    let eligible = lineup.eligible_watchlists();
    let eligible_count = eligible.len();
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
        name: lineup.identity().name.clone(),
        custom_href,
        is_custom,
        eligible_count,
        featured,
        upcoming,
        show_view_all,
    }
}
