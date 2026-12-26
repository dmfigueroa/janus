use super::model::{FEATURED_LIMIT, UPCOMING_LIMIT, watch_now_key};
use super::{CustomLineup, LineupOverview, LineupPreview, LineupReference, StagedLineup, WatchNow};
use crate::features::watchlists::{
    WatchlistSummary, WatchlistSurface,
    browse::{BrowseCard, lineup_card, mark_priority_covers, next_item_with_parent_label},
    format::format_count,
};
use std::collections::HashSet;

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
pub enum WatchNowView {
    Empty,
    Picker(Vec<WatchNowPick>),
    Stage(WatchNowStage),
}

impl WatchNowView {
    pub fn new(watch_now: &WatchNow) -> Self {
        match watch_now {
            WatchNow::Empty => Self::Empty,
            WatchNow::Stage(staged) => Self::Stage(WatchNowStage::from(staged)),
            WatchNow::Picker(previews) => {
                let mut seen_art = HashSet::new();
                let picks = previews
                    .iter()
                    .map(|preview| {
                        let mut pick = WatchNowPick::from(preview);
                        for card in &mut pick.featured {
                            card.transition_art = seen_art.insert(card.id);
                        }
                        pick
                    })
                    .collect();
                Self::Picker(picks)
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }

    pub fn active_lineup_view(&self) -> Option<&WatchNowStage> {
        match self {
            Self::Stage(stage) => Some(stage),
            _ => None,
        }
    }

    pub fn lineups(&self) -> &[WatchNowPick] {
        match self {
            Self::Picker(lineups) => lineups,
            _ => &[],
        }
    }
}

#[derive(Debug)]
pub struct CustomLineupView {
    pub id: i64,
    pub name: String,
    pub cards: Vec<BrowseCard>,
    pub empty: bool,
    pub next_offset: Option<usize>,
}

impl CustomLineupView {
    pub fn from_lineup(lineup: &CustomLineup, next_offset: Option<usize>) -> Self {
        let mut view = Self::from_lineup_chunk(lineup, next_offset);
        mark_priority_covers(&mut view.cards);
        view
    }

    pub fn from_lineup_chunk(lineup: &CustomLineup, next_offset: Option<usize>) -> Self {
        let scope = format!("lineup-{}", lineup.identity.id);
        let cards: Vec<_> = lineup
            .eligible_watchlists
            .iter()
            .map(|summary| lineup_card(summary, WatchlistSurface::Lineup, &scope, Some(lineup.identity.id)))
            .collect();
        let empty = cards.is_empty();
        Self { id: lineup.identity.id, name: lineup.identity.name.clone(), cards, empty, next_offset }
    }

    pub fn more_url(&self, append: bool) -> String {
        let offset = self.next_offset.unwrap_or(0);
        if append {
            format!("/rotations/custom/{}?offset={offset}&append=1", self.id)
        } else {
            format!("/rotations/custom/{}?offset={offset}", self.id)
        }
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
                Some(UpcomingChip {
                    watchlist_id: summary.watchlist.id,
                    label: next_item_with_parent_label(summary.stats.next_unwatched.as_ref()?),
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
    let scope = format!("watch-now-{key}");
    next_up
        .iter()
        .take(FEATURED_LIMIT)
        .map(|summary| lineup_card(summary, WatchlistSurface::WatchNow, &scope, None))
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManageLineupRowView {
    pub key: String,
    pub reference_token: String,
    pub name: String,
    pub is_custom: bool,
    pub custom_id: i64,
    pub custom_href: Option<String>,
    pub description: String,
    pub enabled: bool,
    pub can_move_up: bool,
    pub can_move_down: bool,
    pub row_error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManageLineupsView {
    pub rows: Vec<ManageLineupRowView>,
}

impl ManageLineupsView {
    pub fn from_lineups(lineups: &[LineupOverview]) -> Self {
        let count = lineups.len();
        let rows = lineups
            .iter()
            .enumerate()
            .map(|(index, lineup)| {
                let identity = lineup.identity();
                let (key, is_custom, custom_id, custom_href, description) = match lineup {
                    LineupOverview::System { system_key, .. } => {
                        (format!("system-{}", system_key.as_str()), false, 0, None, "Automatic".to_owned())
                    }
                    LineupOverview::Custom { identity, configured_count, eligible_count } => (
                        format!("custom-{}", identity.id),
                        true,
                        identity.id,
                        Some(format!("/rotations/custom/{}", identity.id)),
                        format!(
                            "Custom · {} {} · {} available now",
                            format_count(*configured_count),
                            if *configured_count == 1 { "list" } else { "lists" },
                            format_count(*eligible_count)
                        ),
                    ),
                };
                ManageLineupRowView {
                    key,
                    reference_token: lineup.reference().to_string(),
                    name: identity.name.clone(),
                    is_custom,
                    custom_id,
                    custom_href,
                    description,
                    enabled: identity.enabled,
                    can_move_up: index > 0,
                    can_move_down: index + 1 < count,
                    row_error: None,
                }
            })
            .collect();
        Self { rows }
    }

    pub fn moved_status(&self, reference: Option<&str>) -> Option<String> {
        let target = reference?;
        self.rows.iter().enumerate().find_map(|(index, row)| {
            (row.reference_token == target)
                .then(|| format!("{} moved to position {} of {}.", row.name, index + 1, self.rows.len()))
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineupEditorSurface {
    #[default]
    Manage,
    Detail,
}

impl LineupEditorSurface {
    pub fn parse(raw: Option<&str>) -> Self {
        if raw == Some("detail") { Self::Detail } else { Self::Manage }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Manage => "manage",
            Self::Detail => "detail",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineupWatchlistChoice {
    pub id: i64,
    pub name: String,
    pub item_count_label: String,
    pub checked: bool,
    pub visible: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineupEditorDraft {
    pub name: String,
    pub selected_ids: Vec<i64>,
    pub search: String,
    pub selected_only: bool,
    pub surface: LineupEditorSurface,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineupEditorView {
    pub title: &'static str,
    pub submit_label: &'static str,
    pub action: String,
    pub surface: LineupEditorSurface,
    pub lineup_id: Option<i64>,
    pub name: String,
    pub search: String,
    pub selected_only: bool,
    pub selected_count: usize,
    pub has_watchlists: bool,
    pub has_visible_choices: bool,
    pub choices: Vec<LineupWatchlistChoice>,
    pub hidden_selected_ids: Vec<i64>,
    pub name_error: Option<String>,
    pub general_error: Option<String>,
}

const MAX_VISIBLE_EDITOR_CHOICES: usize = 100;

impl LineupEditorView {
    pub(crate) fn from_entries(
        lineup_id: Option<i64>,
        draft: LineupEditorDraft,
        watchlists: impl IntoIterator<Item = (i64, String, i64)>,
        name_error: Option<String>,
        general_error: Option<String>,
    ) -> Self {
        let selected: HashSet<i64> = draft.selected_ids.iter().copied().collect();
        let needle = draft.search.to_lowercase();
        let mut choices = Vec::new();
        let mut hidden_selected_ids = Vec::new();
        let mut has_watchlists = false;
        let mut selected_count = 0_usize;
        for (id, name, total) in watchlists {
            has_watchlists = true;
            let checked = selected.contains(&id);
            if checked {
                selected_count += 1;
            }
            let matches_filter = (needle.is_empty()
                || crate::features::watchlists::contains_case_insensitive(&name, &needle))
                && (!draft.selected_only || checked);
            if matches_filter && choices.len() < MAX_VISIBLE_EDITOR_CHOICES {
                choices.push(LineupWatchlistChoice {
                    id,
                    name,
                    item_count_label: format!("{} item{}", format_count(total), if total == 1 { "" } else { "s" }),
                    checked,
                    visible: true,
                });
            } else if checked {
                hidden_selected_ids.push(id);
            }
        }
        let has_visible_choices = !choices.is_empty();
        let (title, submit_label, action) = match lineup_id {
            Some(id) => ("Edit lineup", "Save changes", format!("/rotations/custom/{id}")),
            None => ("Create lineup", "Create lineup", "/rotations".to_owned()),
        };
        Self {
            title,
            submit_label,
            action,
            surface: draft.surface,
            lineup_id,
            name: draft.name,
            search: draft.search,
            selected_only: draft.selected_only,
            selected_count,
            has_watchlists,
            has_visible_choices,
            choices,
            hidden_selected_ids,
            name_error,
            general_error,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineupDeleteView {
    pub lineup_id: i64,
    pub name: String,
    pub action: String,
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::lineups::{LineupKind, SystemLineupKey};
    use crate::features::watchlists::{WatchlistStats, test_record};

    fn sample_summary(id: i64, name: &str) -> WatchlistSummary {
        WatchlistSummary {
            watchlist: test_record(id, name),
            stats: WatchlistStats {
                total_items: 1,
                watched_items: 0,
                progress: 0,
                next_unwatched: None,
                cover_image: None,
                cover_media_type: None,
            },
        }
    }

    #[test]
    fn picker_deduplicates_transition_art_across_previews() {
        let first = LineupPreview {
            identity: crate::database::entities::lineups::Model {
                id: 1,
                kind: LineupKind::System,
                system_key: Some(SystemLineupKey::Movie),
                name: "Movies".to_owned(),
                enabled: true,
                rank: 1,
            },
            reference: LineupReference::System(SystemLineupKey::Movie),
            eligible_count: 2,
            next_up: vec![sample_summary(41, "Shared"), sample_summary(42, "First Only")],
        };
        let second = LineupPreview {
            identity: crate::database::entities::lineups::Model {
                id: 2,
                kind: LineupKind::Custom,
                system_key: None,
                name: "Weekend".to_owned(),
                enabled: true,
                rank: 2,
            },
            reference: LineupReference::Custom(2),
            eligible_count: 2,
            next_up: vec![sample_summary(41, "Shared"), sample_summary(43, "Second Only")],
        };
        let view = WatchNowView::new(&WatchNow::Picker(vec![first, second]));
        let picks = view.lineups();
        assert_eq!(picks.len(), 2);
        assert!(picks[0].featured[0].transition_art);
        assert!(picks[0].featured[1].transition_art);
        assert!(!picks[1].featured[0].transition_art);
        assert!(picks[1].featured[1].transition_art);
    }
}
