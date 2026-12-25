use crate::common;

use common::mcp_contract::{assert_accepted_matches_declared, assert_output_matches};
use janus_v2::mcp::batched::{BatchEntry, CreatedWatchlist, contract, contracts, internal_error, render};
use serde_json::Value;

fn assert_batch_output(name: &str, value: &Value) {
    let contract = contract(name).unwrap_or_else(|| panic!("{name} is not a batch contract"));
    assert_output_matches(contract.name, &contract.tool, value);
}

#[test]
fn every_batch_contract_accepts_exactly_its_declared_fields() {
    for contract in contracts() {
        assert_accepted_matches_declared(contract.name, &contract.tool, contract.accepted);
    }
}

#[test]
fn all_batch_result_envelopes_satisfy_their_output_schemas() {
    let write_results = render(vec![
        BatchEntry::done("created", "Watchlist created.").with_watchlist(CreatedWatchlist {
            id: 1,
            name: "Shows".into(),
            description: None,
            item_order_mode: "release",
        }),
        BatchEntry::done("updated", "Watchlist updated.").with_watchlist_id(1),
        BatchEntry::failed("not_found", "Watchlist not found.").with_watchlist_id(9),
        BatchEntry::failed("validation_error", "Name is required"),
        internal_error(),
    ]);
    assert_batch_output("create_watchlists", &write_results);
    assert_batch_output("update_watchlists", &write_results);

    let reorder_results = render(vec![
        BatchEntry::done("reordered", "Watchlist items reordered.")
            .with_watchlist_id(1)
            .with_moved_item_id(2)
            .with_reference_item_id(3),
        BatchEntry::failed("not_found", "Watchlist not found."),
    ]);
    assert_batch_output("reorder_watchlist_items", &reorder_results);

    let edit_results = render(vec![
        BatchEntry::done("edited", "Watchlist item edited.").with_watchlist_id(1).with_watchlist_item_id(2),
        BatchEntry::failed("not_found", "Watchlist item not found.").with_watchlist_id(1).with_watchlist_item_id(999),
        BatchEntry::failed("validation_error", "No fields to update.").with_watchlist_id(1).with_watchlist_item_id(2),
        internal_error(),
    ]);
    assert_batch_output("edit_watchlist_items", &edit_results);

    let watched_results = render(vec![
        BatchEntry::done("watched_updated", "Watchlist item watched state updated.").with_watchlist_item_id(101),
        BatchEntry::failed("not_found", "Item not found.").with_watchlist_item_id(999),
        BatchEntry::failed("validation_error", "watchlistItemId and isWatched are required.")
            .with_watchlist_item_id(101),
        internal_error(),
    ]);
    assert_batch_output("set_watchlist_items_watched", &watched_results);

    let skip_results = render(vec![
        BatchEntry::done("skipped", "Watchlist skipped.").with_watchlist_id(41),
        BatchEntry::failed("validation_error", "Paused watchlists cannot be skipped.").with_watchlist_id(42),
        BatchEntry::failed("not_found", "Watchlist not found.").with_watchlist_id(999_999),
        internal_error(),
    ]);
    assert_batch_output("skip_watchlists", &skip_results);
}
