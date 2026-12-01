//! Single Condition coverage for addition write-result envelopes.

use janus_v2::addition::{Unchanged, WatchlistWriteResult, WriteFailure};

#[test]
fn added_count_selects_the_added_code() {
    let added = WatchlistWriteResult::from_count(
        2,
        "Added to watchlist",
        Unchanged::Duplicate("Already in watchlist".into()),
    );
    assert!(added.success());
    assert_eq!(added.code(), "added");
    assert_eq!(added.affected_count(), 2);
}

#[test]
fn zero_count_with_duplicate_unchanged_is_duplicate() {
    let duplicate = WatchlistWriteResult::from_count(
        0,
        "Added to watchlist",
        Unchanged::Duplicate("Already in watchlist".into()),
    );
    assert!(duplicate.success());
    assert_eq!(duplicate.code(), "duplicate");
    assert_eq!(duplicate.affected_count(), 0);
}

#[test]
fn zero_count_with_no_new_items_is_no_new_items() {
    let empty = WatchlistWriteResult::from_count(
        0,
        "Added 0 new episodes to watchlist",
        Unchanged::NoNewItems("No new episodes found for this show".into()),
    );
    assert_eq!(empty.code(), "no_new_items");
    assert_eq!(empty.message(), "No new episodes found for this show");
}

#[test]
fn failures_report_zero_affected_items() {
    let failure = WatchlistWriteResult::failed(WriteFailure::NotFound, "Watchlist not found.");
    assert!(!failure.success());
    assert_eq!(failure.code(), "not_found");
    assert_eq!(failure.affected_count(), 0);
}
