//! Single Condition coverage for addition destination validation.

use janus_v2::{
    ItemOrderMode,
    addition::{DestinationFailure, InsertionPosition, validate_addition_destination},
};

#[test]
fn missing_watchlist_is_not_found() {
    assert_eq!(
        validate_addition_destination(None, None),
        Err(DestinationFailure::NotFound)
    );
}

#[test]
fn custom_order_requires_an_insertion_position() {
    assert_eq!(
        validate_addition_destination(Some(ItemOrderMode::Custom), None),
        Err(DestinationFailure::InsertionChoiceRequired)
    );
}

#[test]
fn custom_order_accepts_an_explicit_position() {
    assert_eq!(
        validate_addition_destination(Some(ItemOrderMode::Custom), Some(InsertionPosition::End)),
        Ok(())
    );
}

#[test]
fn release_order_rejects_anchor_positions() {
    assert_eq!(
        validate_addition_destination(
            Some(ItemOrderMode::Release),
            Some(InsertionPosition::Before)
        ),
        Err(DestinationFailure::NotCustomMode)
    );
}

#[test]
fn release_order_allows_absent_or_beginning_positions() {
    for position in [None, Some(InsertionPosition::Beginning)] {
        assert_eq!(
            validate_addition_destination(Some(ItemOrderMode::Release), position),
            Ok(()),
            "{position:?}"
        );
    }
}
