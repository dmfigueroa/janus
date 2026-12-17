use super::{CustomLineup, LineupPreview, LineupReference, StagedLineup, WatchNow};
use crate::features::watchlists::WatchlistSummary;
use crate::features::watchlists::browse::{
    BrowseCard, lineup_card, mark_priority_covers, next_item_with_parent_label,
};
use crate::features::watchlists::format::format_count;

pub(super) const FEATURED_LIMIT: usize = 3;
pub(super) const UPCOMING_LIMIT: usize = 6;

#[derive(Debug)]
pub struct UpcomingChip {
    pub watchlist_id: i64,
    pub label: String,
}

#[derive(Debug)]
pub struct WatchNowStage {
    pub key: String,
    pub name: String,
    pub custom_href: Option<String>,
    pub featured: Vec<BrowseCard>,
    pub upcoming: Vec<UpcomingChip>,
    pub show_view_all: bool,
    pub other_lineups_visible: bool,
}

#[derive(Debug)]
pub struct WatchNowPick {
    pub key: String,
    pub name: String,
    pub is_custom: bool,
    pub eligible_count: usize,
    pub featured: Vec<BrowseCard>,
}

impl WatchNowPick {
    pub fn eligible_label(&self) -> String {
        format_count(self.eligible_count)
    }
}

#[derive(Debug)]
pub struct WatchNowView {
    pub lineups: Vec<WatchNowPick>,
    stage: Option<WatchNowStage>,
}

impl WatchNowView {
    pub fn new(watch_now: &WatchNow) -> Self {
        match watch_now {
            WatchNow::Empty => Self {
                lineups: Vec::new(),
                stage: None,
            },
            WatchNow::Stage(staged) => Self {
                lineups: Vec::new(),
                stage: Some(WatchNowStage::from(staged)),
            },
            WatchNow::Picker(previews) => Self {
                lineups: previews.iter().map(WatchNowPick::from).collect(),
                stage: None,
            },
        }
    }

    pub fn is_empty(&self) -> bool {
        self.stage.is_none() && self.lineups.is_empty()
    }

    pub fn active_lineup_view(&self) -> Option<&WatchNowStage> {
        self.stage.as_ref()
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

pub(super) fn watch_now_key(reference: LineupReference) -> String {
    match reference {
        LineupReference::System(system_key) => format!("system-{}", system_key.as_str()),
        LineupReference::Custom(id) => format!("custom-{id}"),
    }
}

impl From<&StagedLineup> for WatchNowStage {
    fn from(staged: &StagedLineup) -> Self {
        let key = watch_now_key(staged.reference);
        let mut featured = featured_cards(&staged.next_up, &key);
        mark_priority_covers(&mut featured);
        let upcoming = staged
            .next_up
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
        let custom_href = match staged.reference {
            LineupReference::System(_) => None,
            LineupReference::Custom(id) => Some(format!("/rotations/custom/{id}")),
        };
        Self {
            key,
            name: staged.identity.name.clone(),
            show_view_all: custom_href.is_some() && staged.has_more,
            custom_href,
            featured,
            upcoming,
            other_lineups_visible: staged.other_lineups_visible,
        }
    }
}

impl From<&LineupPreview> for WatchNowPick {
    fn from(preview: &LineupPreview) -> Self {
        let key = watch_now_key(preview.reference);
        Self {
            featured: featured_cards(&preview.next_up, &key),
            key,
            name: preview.identity.name.clone(),
            is_custom: matches!(preview.reference, LineupReference::Custom(_)),
            eligible_count: preview.eligible_count,
        }
    }
}

fn featured_cards(next_up: &[WatchlistSummary], key: &str) -> Vec<BrowseCard> {
    let menu_scope = format!("watch-now-{key}");
    next_up
        .iter()
        .take(FEATURED_LIMIT)
        .map(|summary| lineup_card(summary, "watch-now", "#watch-now", &menu_scope, None))
        .collect()
}
