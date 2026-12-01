mod common;

use common::mcp_contract::{assert_accepted_matches_declared, assert_output_matches};
use janus_v2::mcp::batched::{BatchEntry, contract, contracts, internal_error, render};
use serde_json::{Value, json};

fn assert_batch_output(name: &str, value: &Value) {
    let contract = contract(name).unwrap_or_else(|| panic!("{name} is not a batch contract"));
    assert_output_matches(contract.name, &contract.tool, value);
}

fn created() -> BatchEntry {
    BatchEntry::done("created", "Watchlist created.").with(
        "watchlist",
        json!({"id": 1, "name": "Shows", "description": null, "itemOrderMode": "release"}),
    )
}

#[test]
fn every_batch_contract_accepts_exactly_its_declared_fields() {
    for contract in contracts() {
        assert_accepted_matches_declared(contract.name, &contract.tool, contract.accepted);
    }
}

#[test]
fn write_results_satisfy_the_shared_batch_schema() {
    let rendered = render(vec![
        created(),
        BatchEntry::done("updated", "Watchlist updated.").with("watchlistId", json!(1)),
        BatchEntry::failed("not_found", "Watchlist not found.").with("watchlistId", json!(9)),
        BatchEntry::failed("validation_error", "Name is required"),
        internal_error(),
    ]);
    assert_batch_output("create_watchlists", &rendered);
    assert_batch_output("update_watchlists", &rendered);
}

#[test]
fn reorder_results_satisfy_the_reorder_schema() {
    let rendered = render(vec![
        BatchEntry::done("reordered", "Watchlist items reordered.")
            .with("watchlistId", json!(1))
            .with("movedItemId", json!(2))
            .with("referenceItemId", json!(3)),
        BatchEntry::failed("not_found", "Watchlist not found."),
    ]);
    assert_batch_output("reorder_watchlist_items", &rendered);
}

#[test]
fn edit_item_results_satisfy_the_edit_items_schema() {
    let rendered = render(vec![
        BatchEntry::done("edited", "Watchlist item edited.")
            .with("watchlistId", json!(1))
            .with("watchlistItemId", json!(2)),
        BatchEntry::failed("not_found", "Watchlist item not found.")
            .with("watchlistId", json!(1))
            .with("watchlistItemId", json!(999)),
        BatchEntry::failed("validation_error", "No fields to update.")
            .with("watchlistId", json!(1))
            .with("watchlistItemId", json!(2)),
        internal_error(),
    ]);
    assert_batch_output("edit_watchlist_items", &rendered);
}

#[test]
fn watched_results_satisfy_the_watched_schema() {
    let rendered = render(vec![
        BatchEntry::done("watched_updated", "Watchlist item watched state updated.")
            .with("watchlistItemId", json!(101)),
        BatchEntry::failed("not_found", "Item not found.").with("watchlistItemId", json!(999)),
        BatchEntry::failed(
            "validation_error",
            "watchlistItemId and isWatched are required.",
        )
        .with("watchlistItemId", json!(101)),
        internal_error(),
    ]);
    assert_batch_output("set_watchlist_items_watched", &rendered);
}

#[test]
fn render_keeps_entry_order() {
    let rendered = render(vec![
        BatchEntry::failed("validation_error", "First"),
        BatchEntry::done("created", "Second"),
    ]);
    let results = rendered["results"].as_array().unwrap();
    assert_eq!(results[0]["index"], 0);
    assert_eq!(results[1]["index"], 1);
}

#[test]
fn render_keeps_entry_messages_and_codes() {
    let rendered = render(vec![
        BatchEntry::failed("validation_error", "First"),
        BatchEntry::done("created", "Second"),
    ]);
    let results = rendered["results"].as_array().unwrap();
    assert_eq!(results[0]["message"], "First");
    assert_eq!(results[1]["code"], "created");
}
