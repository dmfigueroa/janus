//! Destination watchlist choices for search additions.
//!
//! Choices are ordered by `last_item_added_at` descending (falling back to
//! `created_at`) so the watchlist the user most recently created or populated
//! is anticipated first unless an explicit `?watchlist=` context overrides it.

use crate::features::watchlists::{ItemOrderMode, WatchlistRecord};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ListChoice {
    pub(crate) id: i64,
    pub(crate) name: String,
    pub(crate) custom: bool,
}

impl ListChoice {
    pub(crate) fn is_selected(&self, selected_id: &Option<i64>) -> bool {
        *selected_id == Some(self.id)
    }

    pub(crate) fn is_anticipated(&self, anticipated_id: &Option<i64>) -> bool {
        *anticipated_id == Some(self.id)
    }
}

pub(crate) fn find_choice(
    choices: &[ListChoice],
    watchlist_id: Option<i64>,
) -> Option<&ListChoice> {
    watchlist_id.and_then(|id| choices.iter().find(|choice| choice.id == id))
}

pub(crate) fn anticipated_choice(
    choices: &[ListChoice],
    preferred_id: Option<i64>,
) -> Option<&ListChoice> {
    find_choice(choices, preferred_id).or_else(|| choices.first())
}

pub(crate) fn last_added_choices<'a>(
    records: impl IntoIterator<Item = &'a WatchlistRecord>,
) -> Vec<ListChoice> {
    let mut ordered = records.into_iter().collect::<Vec<_>>();
    ordered.sort_by(|left, right| {
        last_added_at(right)
            .cmp(last_added_at(left))
            .then(right.id.cmp(&left.id))
    });
    ordered
        .into_iter()
        .map(|summary| ListChoice {
            id: summary.id,
            name: summary.name.clone(),
            custom: summary.item_order_mode == ItemOrderMode::Custom,
        })
        .collect()
}

pub(crate) fn filter_choices(choices: Vec<ListChoice>, query: &str) -> Vec<ListChoice> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return choices;
    }
    choices
        .into_iter()
        .filter(|choice| choice.name.to_lowercase().contains(&needle))
        .collect()
}

fn last_added_at(summary: &WatchlistRecord) -> &str {
    summary
        .last_item_added_at
        .as_deref()
        .unwrap_or(&summary.created_at)
}
