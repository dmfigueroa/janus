//! Single Condition coverage for stored item order modes.

use janus_v2::ItemOrderMode;

#[test]
fn item_order_mode_decodes_release_and_custom() {
    for (stored, expected) in [
        ("release", ItemOrderMode::Release),
        ("custom", ItemOrderMode::Custom),
    ] {
        assert_eq!(ItemOrderMode::from_stored(stored).unwrap(), expected);
    }
}

#[test]
fn item_order_mode_rejects_unknown_stored_values() {
    let error = ItemOrderMode::from_stored("sideways").unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Unsupported watchlist item order mode: sideways"),
        "{error}"
    );
}
