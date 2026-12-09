//! Destination watchlist choices for the search detail sheet.
//!
//! v1's picker requests `orderBy: lastAdded` descending, so recent additions
//! appear first. The detail sheet starts with no choice; the browser enables
//! Add only after the user picks one.

use crate::features::watchlists::{ItemOrderMode, WatchlistSummary};

pub(crate) struct ListChoice {
    pub(crate) id: i64,
    pub(crate) name: String,
    pub(crate) custom: bool,
}

impl ListChoice {
    pub(crate) fn is_selected(&self, selected_id: &Option<i64>) -> bool {
        *selected_id == Some(self.id)
    }
}

pub(crate) fn last_added_choices(summaries: &[WatchlistSummary]) -> Vec<ListChoice> {
    let mut ordered = summaries.iter().collect::<Vec<_>>();
    ordered.sort_by(|left, right| {
        last_added_at(right)
            .cmp(last_added_at(left))
            .then(right.watchlist.id.cmp(&left.watchlist.id))
    });
    ordered
        .into_iter()
        .map(|summary| ListChoice {
            id: summary.watchlist.id,
            name: summary.watchlist.name.clone(),
            custom: summary.watchlist.item_order_mode == ItemOrderMode::Custom,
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

fn last_added_at(summary: &WatchlistSummary) -> &str {
    summary
        .watchlist
        .last_item_added_at
        .as_deref()
        .unwrap_or(&summary.watchlist.created_at)
}
