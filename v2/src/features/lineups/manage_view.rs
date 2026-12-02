use super::{CustomLineup, Lineup, LineupReference, SystemLineupKey};
use crate::features::watchlists::WatchlistSummary;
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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManageLineupsView {
    pub rows: Vec<ManageLineupRowView>,
}

impl ManageLineupsView {
    pub fn from_lineups(lineups: &[Lineup]) -> Self {
        let count = lineups.len();
        let rows = lineups
            .iter()
            .enumerate()
            .map(|(index, lineup)| row_from_lineup(lineup, index, count))
            .collect();
        Self { rows }
    }
}

fn row_from_lineup(lineup: &Lineup, index: usize, count: usize) -> ManageLineupRowView {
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
                Some(format!("/v2/rotations/custom/{}", custom.identity.id)),
                format!("Custom · {configured} {list_word} · {eligible} available now"),
            )
        }
    };
    ManageLineupRowView {
        key,
        reference_token: format_reference_token(reference),
        name: identity.name.clone(),
        is_custom,
        custom_id,
        custom_href,
        description,
        enabled: identity.enabled,
        can_move_up: index > 0,
        can_move_down: index + 1 < count,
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
        let mut choices = Vec::with_capacity(watchlists.len());
        let mut selected_count = 0;
        let mut has_visible_choices = false;
        for summary in watchlists {
            let id = summary.watchlist.id;
            let checked = selected_set.contains(&id);
            if checked {
                selected_count += 1;
            }
            let matches_search = search_lower.is_empty()
                || summary
                    .watchlist
                    .name
                    .to_lowercase()
                    .contains(&search_lower);
            let visible = matches_search && (!draft.selected_only || checked);
            if visible {
                has_visible_choices = true;
            }
            choices.push(LineupWatchlistChoice {
                id,
                name: summary.watchlist.name.clone(),
                checked,
                visible,
            });
        }
        let action = match lineup_id {
            Some(id) => format!("/v2/rotations/custom/{id}"),
            None => "/v2/rotations".to_owned(),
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
            action: format!("/v2/rotations/custom/{}/delete", lineup.identity.id),
            error,
        }
    }
}

pub fn format_reference_token(reference: LineupReference) -> String {
    match reference {
        LineupReference::System(key) => format!("system:{}", key.as_str()),
        LineupReference::Custom(id) => format!("custom:{id}"),
    }
}

pub fn parse_reference_token(token: &str) -> Option<LineupReference> {
    let trimmed = token.trim();
    if let Some(key) = trimmed.strip_prefix("system:") {
        return SystemLineupKey::parse(key).map(LineupReference::System);
    }
    if let Some(raw_id) = trimmed.strip_prefix("custom:") {
        if !raw_id.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        return raw_id
            .parse::<i64>()
            .ok()
            .filter(|id| *id > 0)
            .map(LineupReference::Custom);
    }
    None
}
