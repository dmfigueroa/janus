use super::{CustomLineup, Lineup};
use crate::features::watchlists::{WatchlistSummary, format::format_count};
use std::collections::HashSet;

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
    pub move_up_references: Option<String>,
    pub move_down_references: Option<String>,
    pub row_error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManageLineupsView {
    pub rows: Vec<ManageLineupRowView>,
}

impl ManageLineupsView {
    pub fn from_lineups(lineups: &[Lineup]) -> Self {
        Self::from_lineups_with_error(lineups, None, None)
    }

    pub fn from_lineups_with_error(
        lineups: &[Lineup],
        error_reference: Option<&str>,
        error_message: Option<&str>,
    ) -> Self {
        let tokens: Vec<String> = lineups
            .iter()
            .map(|entry| entry.reference().to_string())
            .collect();
        let count = lineups.len();
        let rows = lineups
            .iter()
            .enumerate()
            .map(|(index, lineup)| {
                let mut row = row_from_lineup(lineup, index, count, &tokens);
                if let (Some(target), Some(message)) = (error_reference, error_message)
                    && row.reference_token == target
                {
                    row.row_error = Some(message.to_owned());
                }
                row
            })
            .collect();
        Self { rows }
    }

    pub fn moved_status(&self, reference: Option<&str>) -> Option<String> {
        let target = reference?;
        let total = self.rows.len();
        self.rows.iter().enumerate().find_map(|(index, row)| {
            (row.reference_token == target)
                .then(|| format!("{} moved to position {} of {total}.", row.name, index + 1))
        })
    }
}

fn swapped_references(tokens: &[String], first: usize, second: usize) -> String {
    let mut next = tokens.to_vec();
    next.swap(first, second);
    next.join(",")
}

fn row_from_lineup(
    lineup: &Lineup,
    index: usize,
    count: usize,
    tokens: &[String],
) -> ManageLineupRowView {
    let identity = lineup.identity();
    let reference = lineup.reference();
    let (key, is_custom, custom_id, custom_href, description) = match lineup {
        Lineup::System(system) => (
            format!("system-{}", system.system_key.as_str()),
            false,
            0,
            None,
            "Automatic".to_owned(),
        ),
        Lineup::Custom(custom) => {
            let configured = custom.configured_watchlists.len();
            let list_word = if configured == 1 { "list" } else { "lists" };
            let eligible = custom.eligible_watchlists.len();
            (
                format!("custom-{}", custom.identity.id),
                true,
                custom.identity.id,
                Some(format!("/rotations/custom/{}", custom.identity.id)),
                format!(
                    "Custom · {} {list_word} · {} available now",
                    format_count(configured),
                    format_count(eligible)
                ),
            )
        }
    };
    ManageLineupRowView {
        key,
        reference_token: reference.to_string(),
        name: identity.name.clone(),
        is_custom,
        custom_id,
        custom_href,
        description,
        enabled: identity.enabled,
        can_move_up: index > 0,
        can_move_down: index + 1 < count,
        move_up_references: (index > 0).then(|| swapped_references(tokens, index, index - 1)),
        move_down_references: (index + 1 < count)
            .then(|| swapped_references(tokens, index, index + 1)),
        row_error: None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineupEditorSurface {
    Manage,
    Detail,
}

impl LineupEditorSurface {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw {
            Some("detail") => Self::Detail,
            _ => Self::Manage,
        }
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineupEditorDraft {
    pub name: String,
    pub selected_ids: Vec<i64>,
    pub search: String,
    pub selected_only: bool,
    pub surface: LineupEditorSurface,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineupEditorView {
    pub is_edit: bool,
    pub title: &'static str,
    pub submit_label: &'static str,
    pub action: String,
    pub surface: &'static str,
    pub lineup_id: Option<i64>,
    pub name: String,
    pub search: String,
    pub selected_only: bool,
    pub selected_count: usize,
    pub has_watchlists: bool,
    pub has_visible_choices: bool,
    pub choices: Vec<LineupWatchlistChoice>,
    pub name_error: Option<String>,
    pub general_error: Option<String>,
}

impl LineupEditorView {
    pub fn create(watchlists: &[WatchlistSummary]) -> Self {
        Self::from_draft(
            None,
            LineupEditorDraft {
                name: String::new(),
                selected_ids: Vec::new(),
                search: String::new(),
                selected_only: false,
                surface: LineupEditorSurface::Manage,
            },
            watchlists,
            None,
            None,
        )
    }

    pub fn edit(
        lineup: &CustomLineup,
        watchlists: &[WatchlistSummary],
        surface: LineupEditorSurface,
    ) -> Self {
        let selected_ids = lineup
            .configured_watchlists
            .iter()
            .map(|summary| summary.watchlist.id)
            .collect();
        Self::from_draft(
            Some(lineup.identity.id),
            LineupEditorDraft {
                name: lineup.identity.name.clone(),
                selected_ids,
                search: String::new(),
                selected_only: false,
                surface,
            },
            watchlists,
            None,
            None,
        )
    }

    pub fn from_draft(
        lineup_id: Option<i64>,
        draft: LineupEditorDraft,
        watchlists: &[WatchlistSummary],
        name_error: Option<String>,
        general_error: Option<String>,
    ) -> Self {
        let is_edit = lineup_id.is_some();
        let selected_set: HashSet<i64> = draft.selected_ids.iter().copied().collect();
        let search_lower = draft.search.to_lowercase();
        let choices: Vec<LineupWatchlistChoice> = watchlists
            .iter()
            .map(|summary| {
                let id = summary.watchlist.id;
                let checked = selected_set.contains(&id);
                let matches_search = search_lower.is_empty()
                    || summary
                        .watchlist
                        .name
                        .to_lowercase()
                        .contains(&search_lower);
                let total = summary.stats.total_items;
                LineupWatchlistChoice {
                    id,
                    name: summary.watchlist.name.clone(),
                    item_count_label: format!(
                        "{} item{}",
                        format_count(total),
                        if total == 1 { "" } else { "s" }
                    ),
                    checked,
                    visible: matches_search && (!draft.selected_only || checked),
                }
            })
            .collect();
        let selected_count = choices.iter().filter(|choice| choice.checked).count();
        let has_visible_choices = choices.iter().any(|choice| choice.visible);
        let action = match lineup_id {
            Some(id) => format!("/rotations/custom/{id}"),
            None => "/rotations".to_owned(),
        };
        Self {
            is_edit,
            title: if is_edit {
                "Edit lineup"
            } else {
                "Create lineup"
            },
            submit_label: if is_edit {
                "Save changes"
            } else {
                "Create lineup"
            },
            action,
            surface: draft.surface.as_str(),
            lineup_id,
            name: draft.name,
            search: draft.search,
            selected_only: draft.selected_only,
            selected_count,
            has_watchlists: !watchlists.is_empty(),
            has_visible_choices,
            choices,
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

impl LineupDeleteView {
    pub fn for_lineup(lineup: &CustomLineup, error: Option<String>) -> Self {
        Self {
            lineup_id: lineup.identity.id,
            name: lineup.identity.name.clone(),
            action: format!("/rotations/custom/{}/delete", lineup.identity.id),
            error,
        }
    }
}
