use super::LineupOverview;
use crate::features::watchlists::format::format_count;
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
                    LineupOverview::System { system_key, .. } => (
                        format!("system-{}", system_key.as_str()),
                        false,
                        0,
                        None,
                        "Automatic".to_owned(),
                    ),
                    LineupOverview::Custom {
                        identity,
                        configured_count,
                        eligible_count,
                    } => (
                        format!("custom-{}", identity.id),
                        true,
                        identity.id,
                        Some(format!("/rotations/custom/{}", identity.id)),
                        format!(
                            "Custom · {} {} · {} available now",
                            format_count(*configured_count),
                            if *configured_count == 1 {
                                "list"
                            } else {
                                "lists"
                            },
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
            (row.reference_token == target).then(|| {
                format!(
                    "{} moved to position {} of {}.",
                    row.name,
                    index + 1,
                    self.rows.len()
                )
            })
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
        if raw == Some("detail") {
            Self::Detail
        } else {
            Self::Manage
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
    pub name_error: Option<String>,
    pub general_error: Option<String>,
}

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
        let choices: Vec<_> = watchlists
            .into_iter()
            .map(|(id, name, total)| {
                let checked = selected.contains(&id);
                let visible = (needle.is_empty() || name.to_lowercase().contains(&needle))
                    && (!draft.selected_only || checked);
                LineupWatchlistChoice {
                    id,
                    name,
                    item_count_label: format!(
                        "{} item{}",
                        format_count(total),
                        if total == 1 { "" } else { "s" }
                    ),
                    checked,
                    visible,
                }
            })
            .collect();
        let selected_count = choices.iter().filter(|c| c.checked).count();
        let has_visible_choices = choices.iter().any(|c| c.visible);
        let (title, submit_label, action) = match lineup_id {
            Some(id) => (
                "Edit lineup",
                "Save changes",
                format!("/rotations/custom/{id}"),
            ),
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
            has_watchlists: !choices.is_empty(),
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
